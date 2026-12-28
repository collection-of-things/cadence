//! Pure queue transitions, ported from `apps/desktop/src/coordinator/queue-ops.ts`.

use std::sync::Arc;

use cadence_protocol::{QueueItem, QueueOwner, QueueState, RepeatMode};

pub fn current_item(queue: &QueueState) -> Option<&QueueItem> {
    queue.current()
}

pub fn position_of(queue: &QueueState, queue_id: &str) -> Option<usize> {
    queue.items.iter().position(|item| &*item.queue_id == queue_id)
}

pub fn empty_queue() -> QueueState {
    QueueState::default()
}

/// Copy queue metadata while installing an already-built item vector. Struct-update syntax would
/// clone the old vector only to drop it; queue edits may copy the item vector once, not twice.
fn with_items(queue: &QueueState, items: Vec<QueueItem>) -> QueueState {
    QueueState {
        owner: queue.owner,
        items,
        current_index: queue.current_index,
        shuffle: queue.shuffle,
        shuffle_order: queue.shuffle_order.clone(),
        repeat: queue.repeat,
    }
}

fn play_position_of(queue: &QueueState, item_index: usize) -> usize {
    if !queue.shuffle || queue.shuffle_order.is_none() {
        return item_index;
    }
    queue.shuffle_order.as_ref().and_then(|order| order.iter().position(|&i| i == item_index)).unwrap_or(item_index)
}

fn item_at_play_position(queue: &QueueState, play_pos: isize) -> Option<usize> {
    if play_pos < 0 || play_pos as usize >= queue.items.len() {
        return None;
    }
    if !queue.shuffle || queue.shuffle_order.is_none() {
        return Some(play_pos as usize);
    }
    queue.shuffle_order.as_ref()?.get(play_pos as usize).copied()
}

fn current_index(queue: &QueueState) -> Option<usize> {
    usize::try_from(queue.current_index).ok().filter(|&i| i < queue.items.len())
}

/// Index to play next when `item_index` is treated as the item that ended. This avoids copying
/// a 10,000-entry queue just to evaluate one automatic advance.
pub fn next_index_after_end_from(queue: &QueueState, item_index: usize) -> Option<usize> {
    if queue.items.is_empty() || item_index >= queue.items.len() {
        return None;
    }
    if queue.repeat == RepeatMode::One {
        return Some(item_index);
    }
    let pos = play_position_of(queue, item_index);
    if let Some(next) = item_at_play_position(queue, pos as isize + 1) {
        return Some(next);
    }
    if queue.repeat == RepeatMode::All {
        return item_at_play_position(queue, 0);
    }
    None
}

/// Index to play next on automatic advance (`trackEnded`).
pub fn next_index_after_end(queue: &QueueState) -> Option<usize> {
    if queue.current_index < 0 {
        return None;
    }
    next_index_after_end_from(queue, current_index(queue)?)
}

/// Index for a manual `next`: repeat-one still skips forward.
pub fn next_index_manual(queue: &QueueState) -> Option<usize> {
    if queue.items.is_empty() {
        return None;
    }
    let Some(current) = current_index(queue) else {
        return item_at_play_position(queue, 0);
    };
    let pos = play_position_of(queue, current);
    if let Some(next) = item_at_play_position(queue, pos as isize + 1) {
        return Some(next);
    }
    if queue.repeat == RepeatMode::All {
        return item_at_play_position(queue, 0);
    }
    None
}

/// Index for a manual `previous` in play order.
pub fn previous_index_manual(queue: &QueueState) -> Option<usize> {
    if queue.items.is_empty() || queue.current_index < 0 {
        return None;
    }
    let current = current_index(queue)?;
    let pos = play_position_of(queue, current);
    if let Some(prev) = item_at_play_position(queue, pos as isize - 1) {
        return Some(prev);
    }
    if queue.repeat == RepeatMode::All {
        return item_at_play_position(queue, queue.items.len() as isize - 1);
    }
    None
}

pub fn replace_queue(items: Vec<QueueItem>, start_index: usize) -> QueueState {
    let current_index = if items.is_empty() { -1 } else { start_index.min(items.len() - 1) as i64 };
    QueueState { owner: QueueOwner::Coordinator, items, current_index, shuffle: false, shuffle_order: None, repeat: RepeatMode::Off }
}

/// Insert items so they play immediately after the current play position.
pub fn insert_next(queue: &QueueState, items: Vec<QueueItem>) -> QueueState {
    if items.is_empty() {
        return queue.clone();
    }
    let insert_at = if queue.current_index < 0 {
        queue.items.len()
    } else {
        usize::try_from(queue.current_index).ok().map_or(queue.items.len(), |i| (i + 1).min(queue.items.len()))
    };
    let mut next_items = queue.items.clone();
    let insert_count = items.len();
    next_items.splice(insert_at..insert_at, items);
    if !queue.shuffle || queue.shuffle_order.is_none() {
        return with_items(queue, next_items);
    }
    let new_indices: Vec<usize> = (0..insert_count).map(|i| insert_at + i).collect();
    let mut order = remap_order(queue.shuffle_order.as_deref().unwrap_or(&[]), insert_at, insert_count);
    let play_pos =
        if queue.current_index < 0 { 0 } else { usize::try_from(queue.current_index).ok().map_or(0, |i| play_position_of(queue, i) + 1) };
    let play_pos = play_pos.min(order.len());
    order.splice(play_pos..play_pos, new_indices);
    QueueState { shuffle_order: Some(order), ..with_items(queue, next_items) }
}

fn is_manual(item: &QueueItem) -> bool {
    item.origin.as_ref().is_some_and(|origin| origin.kind == cadence_protocol::OriginKind::Manual)
}

fn rand_index(len: usize, rand: &mut dyn FnMut() -> f64) -> usize {
    if len <= 1 {
        return 0;
    }
    ((rand() * len as f64).floor() as usize).min(len - 1)
}

/// First play-order position after the current track and any contiguous manual Up Next items.
fn play_tail_start(queue: &QueueState, order: &[usize]) -> usize {
    let mut at = if queue.current_index < 0 {
        0
    } else {
        usize::try_from(queue.current_index)
            .ok()
            .map_or(0, |i| order.iter().position(|&idx| idx == i).map_or(order.len(), |pos| (pos + 1).min(order.len())))
    };
    while at < order.len() && queue.items.get(order[at]).is_some_and(is_manual) {
        at += 1;
    }
    at
}

pub fn append(queue: &QueueState, items: Vec<QueueItem>) -> QueueState {
    if items.is_empty() {
        return queue.clone();
    }
    let start = queue.items.len();
    let count = items.len();
    let mut next_items = queue.items.clone();
    next_items.extend(items);
    if !queue.shuffle || queue.shuffle_order.is_none() {
        return with_items(queue, next_items);
    }
    let mut order = queue.shuffle_order.clone().unwrap_or_default();
    order.extend((0..count).map(|i| start + i));
    QueueState { shuffle_order: Some(order), ..with_items(queue, next_items) }
}

/// Append items in base track order; if shuffle mode is active and items are streaming from a
/// container (not manual adds), interleave them uniformly into the remaining unplayed shuffle tail
/// after any manually queued Up Next items.
pub fn append_with_rand(queue: &QueueState, items: Vec<QueueItem>, rand: &mut dyn FnMut() -> f64) -> QueueState {
    if items.is_empty() {
        return queue.clone();
    }
    let manual = items.iter().all(is_manual);
    if !queue.shuffle || queue.shuffle_order.is_none() || manual {
        return append(queue, items);
    }
    let start = queue.items.len();
    let count = items.len();
    let mut next_items = queue.items.clone();
    next_items.extend(items);
    let mut order = queue.shuffle_order.clone().unwrap_or_default();
    let tail_start = play_tail_start(queue, &order);
    for i in 0..count {
        let span = order.len() - tail_start + 1;
        let at = tail_start + rand_index(span, rand);
        order.insert(at, start + i);
    }
    QueueState { shuffle_order: Some(order), ..with_items(queue, next_items) }
}

/// Insert newly streamed items of a shuffled playlist uniformly across the remaining unplayed
/// queue, preserving played history, the current track, and any contiguous manual Up Next items.
pub fn append_shuffled(queue: &QueueState, items: Vec<QueueItem>, rand: &mut dyn FnMut() -> f64) -> QueueState {
    if items.is_empty() {
        return queue.clone();
    }
    let mut tail_start = if queue.current_index < 0 {
        0
    } else {
        usize::try_from(queue.current_index).ok().map_or(queue.items.len(), |i| (i + 1).min(queue.items.len()))
    };
    while tail_start < queue.items.len() && is_manual(&queue.items[tail_start]) {
        tail_start += 1;
    }
    let mut next_items = queue.items.clone();
    let mut order = if queue.shuffle { queue.shuffle_order.clone() } else { None };
    let mut play_tail = order.as_deref().map(|ord| play_tail_start(queue, ord)).unwrap_or(0);
    for item in items {
        let span = next_items.len() - tail_start + 1;
        let pos = tail_start + rand_index(span, rand);
        next_items.insert(pos, item);
        if let Some(ord) = &mut order {
            for idx in ord.iter_mut() {
                if *idx >= pos {
                    *idx += 1;
                }
            }
            let p_span = ord.len() - play_tail + 1;
            let p_at = play_tail + rand_index(p_span, rand);
            ord.insert(p_at, pos);
            play_tail = play_tail.min(ord.len());
        }
    }
    if let Some(order) = order {
        QueueState { shuffle_order: Some(order), ..with_items(queue, next_items) }
    } else {
        with_items(queue, next_items)
    }
}

pub fn remove_by_queue_ids(queue: &QueueState, queue_ids: &[Arc<str>]) -> QueueState {
    let old_current = current_item(queue).cloned();
    let mut old_to_new = vec![None; queue.items.len()];
    let mut kept = Vec::with_capacity(queue.items.len());
    for (old_idx, item) in queue.items.iter().enumerate() {
        if queue_ids.contains(&item.queue_id) {
            continue;
        }
        old_to_new[old_idx] = Some(kept.len());
        kept.push(item.clone());
    }
    let current_index = if let Some(old) = old_current.filter(|it| !queue_ids.contains(&it.queue_id)) {
        kept.iter().position(|it| it.queue_id == old.queue_id).map_or(-1, |i| i as i64)
    } else if queue.current_index >= 0 && !kept.is_empty() {
        (usize::try_from(queue.current_index).unwrap_or(0).min(kept.len() - 1)) as i64
    } else {
        -1
    };
    let shuffle_order = queue
        .shuffle_order
        .as_ref()
        .map(|order| order.iter().filter_map(|old| old_to_new.get(*old).copied().flatten()).collect::<Vec<_>>());
    QueueState { current_index, shuffle_order, ..with_items(queue, kept) }
}

pub fn move_item(queue: &QueueState, from_index: usize, to_index: usize) -> QueueState {
    if from_index >= queue.items.len() || to_index >= queue.items.len() || from_index == to_index {
        return queue.clone();
    }
    let mut items = queue.items.clone();
    let moved = items.remove(from_index);
    items.insert(to_index, moved);
    let remap = |old: usize| {
        if old == from_index {
            to_index
        } else if from_index < to_index && old > from_index && old <= to_index {
            old - 1
        } else if to_index < from_index && old >= to_index && old < from_index {
            old + 1
        } else {
            old
        }
    };
    let current_index =
        if queue.current_index < 0 { -1 } else { usize::try_from(queue.current_index).ok().map_or(-1, |i| remap(i) as i64) };
    let shuffle_order = queue.shuffle_order.as_ref().map(|order| order.iter().map(|&i| remap(i)).collect());
    QueueState { current_index, shuffle_order, ..with_items(queue, items) }
}

/// Fisher–Yates permutation with `first_index` pinned to play position 0.
pub fn make_shuffle_order(length: usize, first_index: usize, rand: &mut dyn FnMut() -> f64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..length).collect();
    for i in (1..length).rev() {
        let j = (rand() * (i + 1) as f64).floor() as usize;
        let j = j.min(i);
        order.swap(i, j);
    }
    if first_index < length
        && let Some(pos) = order.iter().position(|&i| i == first_index)
        && pos > 0
    {
        order[pos] = order[0];
        order[0] = first_index;
    }
    order
}

pub fn set_shuffle(queue: &QueueState, shuffle: bool, rand: &mut dyn FnMut() -> f64) -> QueueState {
    if shuffle == queue.shuffle {
        return queue.clone();
    }
    if !shuffle {
        return QueueState { shuffle: false, ..queue.clone() };
    }
    let first = usize::try_from(queue.current_index).unwrap_or(0);
    let order = make_shuffle_order(queue.items.len(), first, rand);
    QueueState { shuffle: true, shuffle_order: Some(order), ..queue.clone() }
}

fn remap_order(order: &[usize], at: usize, count: usize) -> Vec<usize> {
    order.iter().map(|&i| if i >= at { i + count } else { i }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_protocol::{ArtistRef, Availability, ProviderId, RouteId, TrackRef, TrackSource};

    fn item(id: &str) -> QueueItem {
        QueueItem {
            queue_id: Arc::from(id),
            track: Arc::new(TrackRef {
                id: id.into(),
                route: RouteId::Local,
                provider: ProviderId::Local,
                title: id.into(),
                artists: vec![ArtistRef { name: "a".into(), provider_id: None }],
                album: None,
                duration_ms: 1.0,
                track_number: None,
                disc_number: None,
                year: None,
                genre: None,
                artwork: None,
                source: TrackSource::File { path: id.into(), format: None },
                replay_gain_db: None,
                lyrics: None,
                lyrics_offset_ms: None,
                availability: Availability::Available,
                availability_detail: None,
            }),
            origin: None,
        }
    }

    #[test]
    fn remove_tracks_the_same_current_item() {
        let q = replace_queue(vec![item("a"), item("b"), item("c")], 1);
        let q = remove_by_queue_ids(&q, &[Arc::from("a")]);
        assert_eq!(q.current_index, 0);
        assert_eq!(q.current().map(|it| it.queue_id.as_ref()), Some("b"));
    }

    #[test]
    fn manual_next_ignores_repeat_one_but_end_replays() {
        let q = QueueState { repeat: RepeatMode::One, ..replace_queue(vec![item("a"), item("b")], 0) };
        assert_eq!(next_index_manual(&q), Some(1));
        assert_eq!(next_index_after_end(&q), Some(0));
    }
}
