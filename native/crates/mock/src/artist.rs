//! An artist page with every section a provider can send, made from the mock catalog's own
//! records under this artist's name.

use std::sync::Arc;

use cadence_protocol::{
    ArtistDetails, ArtworkRef, CatalogArtist, CatalogContainer, CatalogEntry, CatalogPage, CatalogSection, CatalogStation, ContainerKind,
    ProviderId, RouteId, TrackRef, now_ms,
};

const BIO: &str = "Every record here began in one small room with the windows open, and it still sounds like it: \
the traffic comes in on the quiet songs and the loud ones push it back out.\nThe first of them was made on borrowed machines \
over a single winter. The ones that followed took longer, travelled further and kept the same habit of leaving the first take \
alone when the first take was right. Years on, the shows are bigger and the songs are slower, but the room is still there, \
and so is the piano nobody has ever managed to tune.\nThis text stands in for the provider's own.";

/// `days` before today as an ISO date.
fn days_ago(days: i64) -> String {
    let z = (now_ms() / 86_400_000.0) as i64 - days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{:02}", day_of_year - (153 * shifted + 2) / 5 + 1)
}

fn section(id: &str, title: &str, entries: Vec<CatalogEntry>) -> CatalogSection {
    CatalogSection { id: id.into(), title: title.into(), subtitle: None, entries }
}

/// The page of `artist`, one of `others`, whose own records come first in every list.
pub(crate) fn page(
    artist: &CatalogArtist,
    tracks: &[Arc<TrackRef>],
    albums: &[Arc<CatalogContainer>],
    others: &[CatalogEntry],
) -> CatalogPage {
    let own_track = |track: &&Arc<TrackRef>| track.artists.iter().any(|by| by.name == artist.name);
    let own_album = |album: &&Arc<CatalogContainer>| album.subtitle.as_deref() == Some(artist.name.as_str());
    let songs: Vec<&Arc<TrackRef>> =
        tracks.iter().filter(own_track).chain(tracks.iter().filter(|t| !own_track(t)).step_by(7)).take(20).collect();
    let records: Vec<&Arc<CatalogContainer>> = albums.iter().filter(own_album).chain(albums.iter().filter(|a| !own_album(a))).collect();

    // A record of the catalog as this artist's, under a name and date of its own.
    let release = |list: &str, index: usize, title: String, items: f64| {
        let record = records[index % records.len()];
        let year = 2024.0 - (index as f64 * 1.7).floor();
        CatalogEntry::Album {
            album: Arc::new(CatalogContainer {
                id: if index == 0 && list == "album" { record.id.clone() } else { format!("{}:{list}-{index}", record.id) },
                title,
                subtitle: Some(artist.name.clone()),
                item_count: Some(items),
                year: Some(year),
                release_date: Some(format!("{year}-09-13")),
                ..(**record).clone()
            }),
        }
    };
    let list = |name: &str, count: usize, items: f64, title: &dyn Fn(usize) -> String| -> Vec<CatalogEntry> {
        if records.is_empty() { Vec::new() } else { (0..count).map(|index| release(name, index, title(index), items)).collect() }
    };
    let song_title = |index: usize| songs.get(index % songs.len().max(1)).map_or_else(String::new, |song| song.title.clone());
    let full = list("album", 13, 12.0, &|index| records[index % records.len()].title.clone());
    let latest = songs.first().zip(records.first()).map(|(song, record)| CatalogEntry::Album {
        album: Arc::new(CatalogContainer {
            id: format!("{}:latest", record.id),
            title: format!("{} - Single", song.title),
            subtitle: Some(artist.name.clone()),
            item_count: Some(2.0),
            release_date: Some(days_ago(9)),
            ..(***record).clone()
        }),
    });
    let playlist = |name: &str, index: usize| CatalogEntry::Playlist {
        playlist: Arc::new(CatalogContainer {
            kind: ContainerKind::Playlist,
            id: format!("pl.{}-{index}", artist.id),
            route: artist.route,
            provider: artist.provider,
            title: format!("{} {name}", artist.name),
            subtitle: Some("Cadence".into()),
            artwork: records.get(index % records.len().max(1)).and_then(|record| record.artwork.clone()),
            item_count: Some(25.0),
            year: None,
            release_date: None,
            is_library_item: false,
        }),
    };
    let similar = others
        .iter()
        .filter_map(|entry| match entry {
            CatalogEntry::Artist { artist: other } if other.id != artist.id => {
                let cover = albums.iter().find(|album| album.subtitle.as_deref() == Some(other.name.as_str()))?.artwork.clone();
                Some(CatalogEntry::Artist { artist: Arc::new(CatalogArtist { artwork: cover, ..(**other).clone() }) })
            }
            _ => None,
        })
        .take(12)
        .collect();

    let cover: Option<ArtworkRef> = records.first().and_then(|record| record.artwork.clone());
    // One artist has a picture for the whole stage; the others have only the square one.
    let wide = cover.clone().filter(|cover| cover.url.ends_with("currents.jpg"));
    let essential = full.iter().take(2).cloned().collect();
    CatalogPage {
        title: Some(artist.name.clone()),
        artwork: cover.clone(),
        artist: Some(ArtistDetails {
            audience: None,
            wide_artwork: wide,
            genre: songs.first().and_then(|song| song.genre.as_ref()?.first().cloned()),
            origin: Some("Perth, Australia".into()),
            born_or_formed: Some("2007".into()),
            is_group: true,
            bio: Some(BIO.into()),
            station: Some(CatalogStation {
                id: format!("ra.{}", artist.id),
                route: RouteId::AppleMusickit,
                provider: ProviderId::Apple,
                name: format!("{} Station", artist.name),
                subtitle: None,
                artwork: cover,
            }),
        }),
        sections: vec![
            section("artist-top-songs", "Top Songs", songs.iter().map(|song| CatalogEntry::Song { track: (*song).clone() }).collect()),
            section("artist-latest-release", "Latest Release", latest.into_iter().collect()),
            section("artist-featured-albums", "Essential Albums", essential),
            section("artist-full-albums", "Albums", full),
            section(
                "artist-singles",
                "Singles & EPs",
                list("single", 14, 1.0, &|index| format!("{} - {}", song_title(index), if index % 4 == 3 { "EP" } else { "Single" })),
            ),
            section("artist-live-albums", "Live Albums", list("live", 2, 18.0, &|index| format!("Live, Night {}", index + 1))),
            section(
                "artist-compilation-albums",
                "Compilations",
                list("best", 3, 22.0, &|index| format!("The Best So Far, Vol. {}", index + 1)),
            ),
            section(
                "artist-featured-playlists",
                "Artist Playlists",
                if records.is_empty() {
                    Vec::new()
                } else {
                    vec![playlist("Essentials", 0), playlist("Deep Cuts", 1), playlist("Influences", 2)]
                },
            ),
            section(
                "artist-appears-on-albums",
                "Appears On",
                albums.iter().rev().filter(|a| !own_album(a)).take(4).map(|album| CatalogEntry::Album { album: album.clone() }).collect(),
            ),
            section("artist-similar-artists", "Similar Artists", similar),
        ],
        ..CatalogPage::default()
    }
}
