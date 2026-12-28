//! Now Playing and the media keys on macOS.

use super::{CommandCallback, ControlMetadata, ControlPlayback, MediaCommand, PlatformControls};
use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSData, NSMutableDictionary, NSNumber, NSString, NSURL};
use objc2_image_io::{
    CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize,
};
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemArtwork, MPMediaItemPropertyAlbumTitle, MPMediaItemPropertyArtist,
    MPMediaItemPropertyArtwork, MPMediaItemPropertyPlaybackDuration, MPMediaItemPropertyTitle, MPNowPlayingInfoCenter,
    MPNowPlayingInfoPropertyElapsedPlaybackTime, MPNowPlayingInfoPropertyPlaybackRate, MPNowPlayingPlaybackState, MPRemoteCommand,
    MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The largest the system draws a cover, on a Retina lock screen. Anything above is only memory.
const COVER_PIXELS: i32 = 640;

pub(super) struct MacControls {
    shown: Arc<Mutex<Shown>>,
    handlers: Vec<(Retained<MPRemoteCommand>, Retained<AnyObject>)>,
}

/// Everything the system was told, since it only takes the whole of it.
#[derive(Default)]
struct Shown {
    metadata: Option<ControlMetadata>,
    progress: Option<Duration>,
    playing: bool,
    /// The last cover that loaded, with where it came from.
    cover: Option<(String, Cover)>,
}

struct Cover(Retained<MPMediaItemArtwork>);

// SAFETY: The artwork is immutable, and so is the image behind it once it is made.
unsafe impl Send for Cover {}

impl PlatformControls for MacControls {
    fn new(on_command: CommandCallback) -> Option<Self> {
        let mut controls = Self { shown: Arc::default(), handlers: Vec::new() };
        // SAFETY: These are plain accessors of a shared object that lives as long as the process.
        let center = unsafe { MPRemoteCommandCenter::sharedCommandCenter() };
        let commands = unsafe {
            [
                (center.togglePlayPauseCommand(), MediaCommand::Toggle),
                (center.playCommand(), MediaCommand::Play),
                (center.pauseCommand(), MediaCommand::Pause),
                (center.previousTrackCommand(), MediaCommand::Previous),
                (center.nextTrackCommand(), MediaCommand::Next),
            ]
        };
        for (command, means) in commands {
            let on_command = on_command.clone();
            controls.handle(command, move |_| on_command(means));
        }
        let position = Retained::into_super(unsafe { center.changePlaybackPositionCommand() });
        controls.handle(position, move |event| {
            if let Some(event) = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>() {
                // SAFETY: A plain accessor.
                on_command(MediaCommand::SetPosition(unsafe { event.positionTime() } * 1000.0));
            }
        });
        Some(controls)
    }

    fn set_metadata(&mut self, metadata: ControlMetadata) {
        let mut shown = lock(&self.shown);
        let wanted = metadata.cover_url.clone();
        // The old cover stays until the new one is there, unless there is none to come.
        if wanted.is_none() {
            shown.cover = None;
        }
        let loaded = shown.cover.as_ref().map(|(url, _)| url);
        let load = wanted.filter(|url| loaded != Some(url));
        // The position belongs to the track before, and the new one follows.
        shown.progress = None;
        shown.metadata = (!metadata.title.is_empty()).then_some(metadata);
        shown.publish();
        drop(shown);
        if let Some(url) = load {
            let shown = self.shown.clone();
            let _ = std::thread::Builder::new().name("cadence-cover".into()).spawn(move || {
                let cover = autoreleasepool(|_| load_cover(&url));
                let mut shown = lock(&shown);
                if shown.metadata.as_ref().and_then(|m| m.cover_url.as_ref()) == Some(&url) {
                    shown.cover = cover.map(|cover| (url, cover));
                    autoreleasepool(|_| shown.publish());
                }
            });
        }
    }

    fn set_playback(&mut self, playback: ControlPlayback) {
        let (state, progress) = match playback {
            ControlPlayback::Stopped => (MPNowPlayingPlaybackState::Stopped, None),
            ControlPlayback::Paused { progress } => (MPNowPlayingPlaybackState::Paused, progress),
            ControlPlayback::Playing { progress } => (MPNowPlayingPlaybackState::Playing, progress),
        };
        let mut shown = lock(&self.shown);
        shown.progress = progress;
        shown.playing = state == MPNowPlayingPlaybackState::Playing;
        shown.publish();
        // SAFETY: A plain setter.
        unsafe { MPNowPlayingInfoCenter::defaultCenter().setPlaybackState(state) };
    }

    fn detach(&mut self) {
        for (command, handler) in self.handlers.drain(..) {
            // SAFETY: The handler is the one this command returned for its block.
            unsafe {
                command.setEnabled(false);
                command.removeTarget(Some(&handler));
            }
        }
        *lock(&self.shown) = Shown::default();
        // SAFETY: Plain setters.
        unsafe {
            let center = MPNowPlayingInfoCenter::defaultCenter();
            center.setNowPlayingInfo(None);
            center.setPlaybackState(MPNowPlayingPlaybackState::Stopped);
        }
    }
}

impl MacControls {
    fn handle(&mut self, command: Retained<MPRemoteCommand>, act: impl Fn(&MPRemoteCommandEvent) + 'static) {
        let block = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            // SAFETY: The system passes an event that lives through the call.
            act(unsafe { event.as_ref() });
            MPRemoteCommandHandlerStatus::Success
        });
        // SAFETY: The block has the type the method asks for, and its captures may be used from any thread.
        let handler = unsafe {
            command.setEnabled(true);
            command.addTargetWithHandler(&block)
        };
        self.handlers.push((command, handler));
    }
}

impl Shown {
    fn publish(&self) {
        let info = self.metadata.as_ref().map(|metadata| self.info(metadata));
        // SAFETY: `None` clears the entry, and each value of the dictionary has the type of its key.
        unsafe { MPNowPlayingInfoCenter::defaultCenter().setNowPlayingInfo(info.as_deref().map(|info| &**info)) };
    }

    fn info(&self, metadata: &ControlMetadata) -> Retained<NSMutableDictionary<NSString, AnyObject>> {
        let info = NSMutableDictionary::<NSString, AnyObject>::new();
        let text = |key: &NSString, text: &str| {
            if !text.is_empty() {
                info.insert(key, &NSString::from_str(text));
            }
        };
        let seconds = |key: &NSString, value: f64| info.insert(key, &NSNumber::new_f64(value));
        // SAFETY: The keys are constants of the framework.
        unsafe {
            text(MPMediaItemPropertyTitle, &metadata.title);
            text(MPMediaItemPropertyArtist, &metadata.artist);
            text(MPMediaItemPropertyAlbumTitle, metadata.album.as_deref().unwrap_or_default());
            if let Some(duration) = metadata.duration {
                seconds(MPMediaItemPropertyPlaybackDuration, duration.as_secs_f64());
            }
            if let Some(progress) = self.progress {
                seconds(MPNowPlayingInfoPropertyElapsedPlaybackTime, progress.as_secs_f64());
                seconds(MPNowPlayingInfoPropertyPlaybackRate, if self.playing { 1.0 } else { 0.0 });
            }
            if let Some((_, Cover(artwork))) = &self.cover {
                info.insert(MPMediaItemPropertyArtwork, artwork);
            }
        }
        info
    }
}

/// Read a cover at the size the system shows it.
fn load_cover(url: &str) -> Option<Cover> {
    let data = NSData::dataWithContentsOfURL(&*NSURL::URLWithString(&NSString::from_str(url))?)?;
    let image = thumbnail(&data)?;
    let size = CGSize::new(CGImage::width(Some(&image)) as f64, CGImage::height(Some(&image)) as f64);
    let image = NSImage::initWithCGImage_size(NSImage::alloc(), &image, size);
    let block = RcBlock::new(move |_: CGSize| NonNull::from(&*image));
    // SAFETY: The block returns an image that it keeps alive itself.
    Some(Cover(unsafe { MPMediaItemArtwork::initWithBoundsSize_requestHandler(MPMediaItemArtwork::alloc(), size, &block) }))
}

fn thumbnail(data: &NSData) -> Option<CFRetained<CGImage>> {
    let data = CFData::from_bytes(&data.to_vec());
    let most = CFNumber::new_i32(COVER_PIXELS);
    let yes = CFBoolean::new(true);
    // SAFETY: The keys are constants of the framework, each with a value of the type it documents.
    unsafe {
        let options = CFDictionary::<CFString, CFType>::from_slices(
            &[
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ],
            &[yes.as_ref(), yes.as_ref(), most.as_ref()],
        );
        CGImageSource::with_data(&data, None)?.thumbnail_at_index(0, Some(options.as_opaque()))
    }
}

fn lock(shown: &Mutex<Shown>) -> std::sync::MutexGuard<'_, Shown> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_is_read_no_larger_than_it_is_shown() {
        let icons = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../apps/desktop/build/icons");
        let cover = load_cover(&format!("file://{icons}/icon.png")).expect("the app icon loads");
        // SAFETY: A plain accessor.
        let size = unsafe { cover.0.bounds() }.size;
        assert!(size.width > 0.0 && size.width <= f64::from(COVER_PIXELS), "{size:?}");
        assert!(load_cover("file:///nowhere/cover.jpg").is_none());
    }
    /// Never sent, since a test must not take Now Playing from whatever is playing.
    #[test]
    fn the_system_is_told_what_there_is_to_tell() {
        let metadata = ControlMetadata {
            title: "Dreams".into(),
            artist: "Fleetwood Mac".into(),
            album: None,
            cover_url: None,
            duration: Some(Duration::from_secs(254)),
        };
        let mut shown = Shown::default();
        // SAFETY: The keys are constants of the framework.
        let (title, album, elapsed, rate) = unsafe {
            (
                MPMediaItemPropertyTitle,
                MPMediaItemPropertyAlbumTitle,
                MPNowPlayingInfoPropertyElapsedPlaybackTime,
                MPNowPlayingInfoPropertyPlaybackRate,
            )
        };
        let info = shown.info(&metadata);
        assert_eq!(info.objectForKey(title).unwrap().downcast_ref::<NSString>().unwrap().to_string(), "Dreams");
        assert!(info.objectForKey(album).is_none() && info.objectForKey(elapsed).is_none());
        (shown.progress, shown.playing) = (Some(Duration::from_millis(47_500)), true);
        let info = shown.info(&metadata);
        let number = |key| info.objectForKey(key).unwrap().downcast_ref::<NSNumber>().unwrap().as_f64();
        assert_eq!((number(elapsed), number(rate)), (47.5, 1.0));
    }
}
