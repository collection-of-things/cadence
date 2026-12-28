use super::{CommandCallback, ControlMetadata, ControlPlayback, MediaCommand, PlatformControls};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::time::Duration;

pub(super) struct WindowsControls {
    controls: MediaControls,
    _window: HiddenWindow,
}

impl PlatformControls for WindowsControls {
    fn new(on_command: CommandCallback) -> Option<Self> {
        let window = HiddenWindow::new()?;
        let config = PlatformConfig { display_name: "Cadence", dbus_name: "cadence", hwnd: Some(window.hwnd()) };
        let mut controls = MediaControls::new(config).ok()?;
        controls
            .attach(move |event| {
                if let Some(command) = media_command(event) {
                    on_command(command);
                }
            })
            .ok()?;

        Some(Self { controls, _window: window })
    }

    fn set_metadata(&mut self, metadata: ControlMetadata) {
        let cover = metadata.cover_url.as_deref().map(windows_cover);
        let cover = cover.as_deref();
        // Windows keeps a field it is not given, so an empty one has to be sent to clear it.
        let entry = |cover_url| MediaMetadata {
            title: Some(metadata.title.as_str()),
            artist: Some(metadata.artist.as_str()),
            album: Some(metadata.album.as_deref().unwrap_or_default()),
            cover_url,
            duration: metadata.duration,
        };
        // A cover that cannot be opened fails the whole update.
        if self.controls.set_metadata(entry(cover)).is_err() && cover.is_some() {
            let _ = self.controls.set_metadata(entry(None));
        }
    }

    fn set_playback(&mut self, playback: ControlPlayback) {
        let playback = match playback {
            ControlPlayback::Stopped => MediaPlayback::Stopped,
            ControlPlayback::Paused { progress } => MediaPlayback::Paused { progress: progress.map(MediaPosition) },
            ControlPlayback::Playing { progress } => MediaPlayback::Playing { progress: progress.map(MediaPosition) },
        };
        let _ = self.controls.set_playback(playback);
    }

    fn detach(&mut self) {
        let _ = self.controls.detach();
    }
}

/// souvlaki cuts `file://` off and opens the rest as a path, so a local cover goes as the plain
/// path behind that prefix, not as an escaped URL.
fn windows_cover(url: &str) -> String {
    match url::Url::parse(url).ok().filter(|url| url.scheme() == "file").and_then(|url| url.to_file_path().ok()) {
        Some(path) => format!("file://{}", path.display()),
        None => url.to_owned(),
    }
}

fn media_command(event: MediaControlEvent) -> Option<MediaCommand> {
    match event {
        MediaControlEvent::Play => Some(MediaCommand::Play),
        MediaControlEvent::Pause => Some(MediaCommand::Pause),
        MediaControlEvent::Toggle => Some(MediaCommand::Toggle),
        MediaControlEvent::Next => Some(MediaCommand::Next),
        MediaControlEvent::Previous => Some(MediaCommand::Previous),
        MediaControlEvent::Stop => Some(MediaCommand::Stop),
        MediaControlEvent::SeekBy(direction, duration) => {
            let amount = duration_ms_to_ms(duration);
            match direction {
                SeekDirection::Forward => Some(MediaCommand::SeekBy(amount)),
                SeekDirection::Backward => Some(MediaCommand::SeekBy(-amount)),
            }
        }
        MediaControlEvent::SetPosition(position) => Some(MediaCommand::SetPosition(duration_ms_to_ms(position.0))),
        // These have no amount in SMTC/macOS events, and Electron did not bind seek buttons to a
        // fixed increment. Volume, shuffle, raise, quit and URI requests belong to other layers.
        MediaControlEvent::Seek(_)
        | MediaControlEvent::SetVolume(_)
        | MediaControlEvent::SetShuffle(_)
        | MediaControlEvent::OpenUri(_)
        | MediaControlEvent::Raise
        | MediaControlEvent::Quit => None,
        _ => None,
    }
}

fn duration_ms_to_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

struct HiddenWindow {
    hwnd: windows_sys::Win32::Foundation::HWND,
    class_name: Vec<u16>,
}

impl HiddenWindow {
    fn new() -> Option<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        use windows_sys::Win32::Foundation::{ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND};
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, RegisterClassExW, WNDCLASSEXW, WS_OVERLAPPED};

        static NEXT_ID: AtomicU32 = AtomicU32::new(0);

        fn wide(text: &str) -> Vec<u16> {
            text.encode_utf16().chain(std::iter::once(0)).collect()
        }

        unsafe extern "system" fn window_proc(
            hwnd: HWND,
            message: u32,
            wparam: windows_sys::Win32::Foundation::WPARAM,
            lparam: windows_sys::Win32::Foundation::LPARAM,
        ) -> windows_sys::Win32::Foundation::LRESULT {
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam) }
        }

        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let class_name = wide(&format!("CadenceMediaKeys-{}-{id}", std::process::id()));
        let window_name = wide("Cadence media keys");
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            if instance.is_null() {
                return None;
            }
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            if RegisterClassExW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }
            Some(Self { hwnd, class_name })
        }
    }

    fn hwnd(&self) -> windows_sys::Win32::Foundation::HWND {
        self.hwnd
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, UnregisterClassW};
        unsafe {
            DestroyWindow(self.hwnd);
            UnregisterClassW(self.class_name.as_ptr(), GetModuleHandleW(std::ptr::null()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_cover_reaches_souvlaki_as_a_plain_path() {
        assert_eq!(windows_cover("file:///C:/Music/A%20B/cover.jpg"), r"file://C:\Music\A B\cover.jpg");
        assert_eq!(windows_cover("https://example.com/a%20b.jpg"), "https://example.com/a%20b.jpg");
    }
}
