//! The folders the local library is built from, with add, remove and rescan.

use cadence_protocol::{ScanPhase, Task};
use cadence_ui::tokens::font;
use cadence_ui::{CatalogCache, Ui, tokens};
use cadence_widgets::{ButtonKind, button};
use rune::{El, FileDialogOptions, LiveRegion, Tx, row, text};

use crate::layout::{block, group, groups, setting, sub};
use crate::state::{Settings, read_library, report};

const FAILED: &str = "Library change failed";

pub fn library(ui: &Ui) -> El {
    let state = ui.feature::<Settings>();
    let scan = &ui.player.scan;
    let scanning = scan.phase == ScanPhase::Scanning;
    let status = if scanning {
        match scan.total {
            Some(total) if total > 0 => format!("Scanning {} of {total}", scan.scanned),
            _ => format!("Scanning {}", scan.scanned),
        }
    } else if let Some(counts) = state.counts {
        let songs = if counts.tracks == 1 { "song" } else { "songs" };
        let albums = if counts.albums == 1 { "album" } else { "albums" };
        format!("{} {songs} in {} {albums}", counts.tracks, counts.albums)
    } else {
        String::new()
    };
    let rescan = button(ButtonKind::Quiet, "set-rescan", "Rescan", scanning || state.roots.is_empty(), |ui, _| {
        change(ui, ui.backend().library_rescan());
    });
    let add = button(ButtonKind::Secondary, "set-add-folder", "Add folder", false, |_, tx| add_folder(tx));
    let status = sub(status).role("status").live_region(LiveRegion::Polite);
    let mut rows = vec![setting("set-folders", "Music folders", Some(status), [rescan, add])];
    if state.roots.is_empty() {
        rows.push(setting("set-no-folders", "No folders yet", Some(sub("Add a folder to find the music inside it.")), []));
    }
    for root in &state.roots {
        let path = root.display().to_string();
        let remove = button(ButtonKind::Quiet, format!("set-remove-{path}"), "Remove", false, {
            let root = root.clone();
            move |ui, _| change(ui, ui.backend().library_remove_roots(vec![root.clone()]))
        });
        let name = text(path.clone()).key("path").font(font::small(400.0)).color(tokens().t2).grow(1.0).shrink().truncate();
        rows.push(block(format!("set-root-{path}")).child(
            row().key("line").w_full().center_y().gap(14.0).child(name.help(path.clone())).child(remove.label(format!("Remove {path}"))),
        ));
    }
    let used = ui.cache.disk_bytes();
    let cache_detail = if used == 0 {
        "Empty — keeps recent pages and artwork up to 64 MB.".to_owned()
    } else {
        format!("{} of 64 MB used for recent pages and artwork.", format_bytes(used))
    };
    let clear = button(ButtonKind::Secondary, "set-clear-cache", "Clear cache", used == 0, |ui, _| {
        CatalogCache::clear_all(ui);
    });
    let cache = group("Cache", [setting("set-cache", "Offline & artwork cache", Some(sub(cache_detail)), [clear])]);
    groups([group("Library", rows), cache])
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.0} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

fn add_folder(tx: &mut Tx) {
    let options = FileDialogOptions { title: "Add music folders".into(), ..FileDialogOptions::default() };
    tx.open_folder(options, |ui: &mut Ui, answer, tx| match answer {
        Ok(Some(folder)) => change(ui, ui.backend().library_add_roots(vec![folder])),
        Ok(None) => {}
        Err(e) => ui.toast(tx, cadence_protocol::RouteId::Local, e.to_string(), false),
    });
}

fn change(ui: &Ui, task: Task<()>) {
    ui.run(task, |ui, tx, result| match result {
        Ok(()) => read_library(ui),
        Err(e) => report(ui, tx, &e, FAILED),
    });
}
