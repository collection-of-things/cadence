#![allow(non_snake_case)]
//! Test-only TLA+ trace recorder matching the four `apps/desktop/spec/tla/` specifications.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use cadence_protocol::{PlaybackLease, PlaybackStatus, QueueState, RouteId};
use parking_lot::Mutex;
use serde::Serialize;

/// TLA+ specification tracked by a [`TraceRecorder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum SpecKind {
    CoordinatorHandoff,
    CoordinatorLease,
    CoordinatorRestore,
    CoordinatorChain,
}

pub type SoundingProbe = Arc<dyn Fn(RouteId) -> bool + Send + Sync>;
pub type BeginPrepareInfo<'a> = (bool, i64, &'a Arc<str>, RouteId, i64, Option<&'a Arc<str>>);
pub type PrefetchIssued<'a> = (&'a Arc<str>, i64, RouteId);
pub type PromotedInfo<'a> = (&'a Arc<str>, Option<PrefetchIssued<'a>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TraceLeaseVal {
    pub t_g: i64,
    pub t_route: &'static str,
    pub t_qid: i64,
}

impl Default for TraceLeaseVal {
    fn default() -> Self {
        Self { t_g: 0, t_route: "none", t_qid: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TracePfVal {
    pub t_qid: i64,
    pub t_gen: i64,
    pub t_route: &'static str,
}

impl Default for TracePfVal {
    fn default() -> Self {
        Self { t_qid: 0, t_gen: 0, t_route: "none" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TraceSiVal {
    pub t_phase: &'static str,
    pub t_idx: i64,
    pub t_advance: bool,
    pub t_issueGen: i64,
    pub t_cand: i64,
    pub t_route: &'static str,
    pub t_prevIdx: i64,
    pub t_endedQid: i64,
    pub t_outgoing: &'static str,
    pub t_stoppedOut: bool,
}

impl Default for TraceSiVal {
    fn default() -> Self {
        Self {
            t_phase: "idle",
            t_idx: 0,
            t_advance: false,
            t_issueGen: 0,
            t_cand: 0,
            t_route: "none",
            t_prevIdx: 0,
            t_endedQid: 0,
            t_outgoing: "none",
            t_stoppedOut: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TraceStartReq {
    pub t_idx: i64,
    pub t_advance: bool,
    pub t_gen: i64,
    pub t_endedQid: i64,
}

#[derive(Clone, Serialize)]
pub struct HandoffStep {
    pub t_action: &'static str,
    pub t_arg_i: i64,
    pub t_arg_q: i64,
    pub t_arg_resolved: bool,
    pub t_gen: i64,
    pub t_lease: TraceLeaseVal,
    pub t_status: &'static str,
    pub t_currentIndex: i64,
    pub t_active: &'static str,
    pub t_sLocal: bool,
    pub t_sYt: bool,
    pub t_pf: TracePfVal,
    pub t_inFlight: Vec<TracePfVal>,
    pub t_armedGen: i64,
    pub t_armedQid: i64,
    pub t_si: TraceSiVal,
    pub t_startQueue: Vec<TraceStartReq>,
    pub t_userStarts: i64,
    pub t_handledEnded: Vec<[i64; 2]>,
    pub t_succ: [i64; 3],
    pub t_removed: Vec<i64>,
}

#[derive(Clone, Serialize)]
pub struct LeaseSpecLeaseVal {
    pub t_g: i64,
    pub t_route: &'static str,
    pub t_qid: &'static str,
}

#[derive(Clone, Serialize)]
pub struct LeaseEndedEntry {
    pub t_g: i64,
    pub t_q: &'static str,
}

#[derive(Clone, Serialize)]
pub struct LeaseStep {
    pub t_action: &'static str,
    pub t_arg_g: i64,
    pub t_arg_r: &'static str,
    pub t_arg_q: &'static str,
    pub t_gen: i64,
    pub t_lease: LeaseSpecLeaseVal,
    pub t_posGen: i64,
    pub t_advGen: i64,
    pub t_advCount: i64,
    pub t_endedSeen: Vec<LeaseEndedEntry>,
    pub t_current: i64,
}

#[derive(Clone, Serialize)]
pub struct RestoreStep {
    pub t_action: &'static str,
    pub t_storedItems: Vec<&'static str>,
    pub t_storedIdx: i64,
    pub t_restored: bool,
    pub t_status: &'static str,
    pub t_position: i64,
    pub t_playsIssued: i64,
    pub t_userPlayed: bool,
    pub t_engineUp: bool,
    pub t_restarted: bool,
}

#[derive(Clone, Serialize)]
pub struct ChainLinkVal {
    pub t_guard: bool,
    pub t_cmd: i64,
}

#[derive(Clone, Serialize)]
pub struct ChainStep {
    pub t_action: &'static str,
    pub t_rejected: bool,
    pub t_links: Vec<ChainLinkVal>,
    pub t_cmdState: [&'static str; 3],
    pub t_userEnqueued: i64,
    pub t_intEnqueued: i64,
    pub t_wedged: bool,
}

#[derive(Clone, Debug)]
pub struct StateView {
    pub generation: i64,
    pub lease: Option<PlaybackLease>,
    pub status: PlaybackStatus,
    pub queue: Arc<QueueState>,
    pub active_route: Option<RouteId>,
    pub has_active_adapter: bool,
    pub pending_prefetch: Option<Arc<str>>,
    pub pending_prefetch_meta: Option<(i64, RouteId)>,
    pub armed_gen: i64,
    pub armed_qid: Option<Arc<str>>,
    pub handled_ended: Vec<(i64, Arc<str>)>,
    pub position_ms: f64,
}

#[derive(Default)]
struct HandoffMirror {
    initial_qids: Vec<Arc<str>>,
    qid_to_id: HashMap<Arc<str>, i64>,
    removed: BTreeSet<i64>,
    start_queue: Vec<TraceStartReq>,
    user_starts: i64,
    in_flight: Vec<TracePfVal>,
    si: TraceSiVal,
    paired_ended_pending: bool,
}

#[derive(Default)]
struct LeaseMirror {
    qid_to_item: HashMap<Arc<str>, &'static str>,
    pos_gen: i64,
    adv_gen: i64,
    adv_count: i64,
    current: i64,
    ended_seen: Vec<LeaseEndedEntry>,
}

#[derive(Default)]
struct RestoreMirror {
    stored_items: Vec<&'static str>,
    stored_idx: i64,
    restored: bool,
    plays_issued: i64,
    user_played: bool,
    engine_up: bool,
    restarted: bool,
}

#[derive(Default)]
struct ChainMirror {
    rejected: bool,
    links: Vec<ChainLinkVal>,
    cmd_state: [&'static str; 3],
    user_enqueued: i64,
    int_enqueued: i64,
    wedged: bool,
}

struct Mirror {
    spec: SpecKind,
    name: String,
    sounding_probe: Option<SoundingProbe>,
    handoff: HandoffMirror,
    lease: LeaseMirror,
    restore: RestoreMirror,
    chain: ChainMirror,
    steps: Vec<serde_json::Value>,
}

/// Records trace steps for one coordinator instance without shared mutable globals.
pub struct TraceRecorder {
    inner: Mutex<Mirror>,
}

pub fn route_str(route: RouteId) -> &'static str {
    match route {
        RouteId::Local => "local",
        RouteId::YoutubeMusic => "yt",
        RouteId::AppleMusickit => "apple",
        RouteId::SpotifyLibrespot | RouteId::SpotifyWeb => "spotify",
    }
}

pub fn status_str(status: PlaybackStatus) -> &'static str {
    match status {
        PlaybackStatus::Stopped => "stopped",
        PlaybackStatus::Loading | PlaybackStatus::Buffering => "loading",
        PlaybackStatus::Playing => "playing",
        PlaybackStatus::Paused => "paused",
        PlaybackStatus::Error => "error",
    }
}

fn push_step<T: Serialize>(steps: &mut Vec<serde_json::Value>, step: &T) {
    steps.push(serde_json::to_value(step).expect("trace step serialization cannot fail"));
}

impl TraceRecorder {
    pub fn new(spec: SpecKind, name: impl Into<String>, sounding_probe: Option<SoundingProbe>) -> Arc<Self> {
        let mut mirror = Mirror {
            spec,
            name: name.into(),
            sounding_probe,
            handoff: HandoffMirror::default(),
            lease: LeaseMirror { current: 1, ..LeaseMirror::default() },
            restore: RestoreMirror { engine_up: true, ..RestoreMirror::default() },
            chain: ChainMirror { cmd_state: ["none", "none", "none"], ..ChainMirror::default() },
            steps: Vec::new(),
        };
        if spec == SpecKind::CoordinatorLease {
            push_step(
                &mut mirror.steps,
                &LeaseStep {
                    t_action: "Init",
                    t_arg_g: 0,
                    t_arg_r: "none",
                    t_arg_q: "none",
                    t_gen: 0,
                    t_lease: LeaseSpecLeaseVal { t_g: 0, t_route: "none", t_qid: "none" },
                    t_posGen: 0,
                    t_advGen: 0,
                    t_advCount: 0,
                    t_endedSeen: Vec::new(),
                    t_current: 1,
                },
            );
        } else if spec == SpecKind::CoordinatorChain {
            push_step(
                &mut mirror.steps,
                &ChainStep {
                    t_action: "Init",
                    t_rejected: false,
                    t_links: Vec::new(),
                    t_cmdState: ["none", "none", "none"],
                    t_userEnqueued: 0,
                    t_intEnqueued: 0,
                    t_wedged: false,
                },
            );
        }
        Arc::new(Self { inner: Mutex::new(mirror) })
    }

    pub fn spec(&self) -> SpecKind {
        self.inner.lock().spec
    }

    pub fn steps_len(&self) -> usize {
        self.inner.lock().steps.len()
    }

    pub fn write_to_dir(&self, dir: &Path) -> std::io::Result<std::path::PathBuf> {
        std::fs::create_dir_all(dir)?;
        let inner = self.inner.lock();
        let file = dir.join(format!("{:?}_{}.json", inner.spec, inner.name));
        let payload = serde_json::json!({
            "spec": inner.spec,
            "name": inner.name,
            "steps": inner.steps,
        });
        std::fs::write(&file, serde_json::to_vec_pretty(&payload).expect("json"))?;
        Ok(file)
    }

    pub fn init_restore(&self, stored_items: Vec<&'static str>, stored_idx: i64) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorRestore {
            return;
        }
        m.restore.stored_items = stored_items.clone();
        m.restore.stored_idx = stored_idx;
        let step = RestoreStep {
            t_action: "Init",
            t_storedItems: stored_items,
            t_storedIdx: stored_idx,
            t_restored: false,
            t_status: "stopped",
            t_position: 0,
            t_playsIssued: 0,
            t_userPlayed: false,
            t_engineUp: true,
            t_restarted: false,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_restore_finished(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorRestore {
            return;
        }
        m.restore.restored = true;
        let step = RestoreStep {
            t_action: "Restore",
            t_storedItems: m.restore.stored_items.clone(),
            t_storedIdx: m.restore.stored_idx,
            t_restored: true,
            t_status: status_str(view.status),
            t_position: view.position_ms.round() as i64,
            t_playsIssued: m.restore.plays_issued,
            t_userPlayed: m.restore.user_played,
            t_engineUp: m.restore.engine_up,
            t_restarted: m.restore.restarted,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_restore_engine_dies(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorRestore {
            return;
        }
        m.restore.engine_up = false;
        let step = RestoreStep {
            t_action: "EngineDies",
            t_storedItems: m.restore.stored_items.clone(),
            t_storedIdx: m.restore.stored_idx,
            t_restored: m.restore.restored,
            t_status: status_str(view.status),
            t_position: view.position_ms.round() as i64,
            t_playsIssued: m.restore.plays_issued,
            t_userPlayed: m.restore.user_played,
            t_engineUp: false,
            t_restarted: m.restore.restarted,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_restore_engine_restarted(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorRestore {
            return;
        }
        m.restore.engine_up = true;
        m.restore.restarted = true;
        m.restore.user_played = false;
        let step = RestoreStep {
            t_action: "EngineRestarted",
            t_storedItems: m.restore.stored_items.clone(),
            t_storedIdx: m.restore.stored_idx,
            t_restored: m.restore.restored,
            t_status: status_str(view.status),
            t_position: view.position_ms.round() as i64,
            t_playsIssued: m.restore.plays_issued,
            t_userPlayed: false,
            t_engineUp: true,
            t_restarted: true,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_restore_user_play(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorRestore {
            return;
        }
        m.restore.plays_issued += 1;
        m.restore.user_played = true;
        let step = RestoreStep {
            t_action: "UserPlay",
            t_storedItems: m.restore.stored_items.clone(),
            t_storedIdx: m.restore.stored_idx,
            t_restored: m.restore.restored,
            t_status: status_str(view.status),
            t_position: view.position_ms.round() as i64,
            t_playsIssued: m.restore.plays_issued,
            t_userPlayed: true,
            t_engineUp: m.restore.engine_up,
            t_restarted: m.restore.restarted,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_restore_user_pause(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorRestore {
            return;
        }
        let step = RestoreStep {
            t_action: "UserPause",
            t_storedItems: m.restore.stored_items.clone(),
            t_storedIdx: m.restore.stored_idx,
            t_restored: m.restore.restored,
            t_status: status_str(view.status),
            t_position: view.position_ms.round() as i64,
            t_playsIssued: m.restore.plays_issued,
            t_userPlayed: m.restore.user_played,
            t_engineUp: m.restore.engine_up,
            t_restarted: m.restore.restarted,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_chain_enqueue_user(&self) -> i64 {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorChain {
            return 0;
        }
        let idx = m.chain.user_enqueued as usize;
        m.chain.user_enqueued += 1;
        let cmd_id = m.chain.user_enqueued;
        m.chain.links.push(ChainLinkVal { t_guard: true, t_cmd: cmd_id });
        if idx < 3 {
            m.chain.cmd_state[idx] = "queued";
        }
        let step = ChainStep {
            t_action: "EnqueueUser",
            t_rejected: m.chain.rejected,
            t_links: m.chain.links.clone(),
            t_cmdState: m.chain.cmd_state,
            t_userEnqueued: m.chain.user_enqueued,
            t_intEnqueued: m.chain.int_enqueued,
            t_wedged: m.chain.wedged,
        };
        push_step(&mut m.steps, &step);
        cmd_id
    }

    pub fn on_chain_enqueue_internal(&self) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorChain {
            return;
        }
        m.chain.int_enqueued += 1;
        m.chain.links.push(ChainLinkVal { t_guard: true, t_cmd: 0 });
        let step = ChainStep {
            t_action: "EnqueueInternal",
            t_rejected: m.chain.rejected,
            t_links: m.chain.links.clone(),
            t_cmdState: m.chain.cmd_state,
            t_userEnqueued: m.chain.user_enqueued,
            t_intEnqueued: m.chain.int_enqueued,
            t_wedged: m.chain.wedged,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_chain_run_link(&self, cmd_id: Option<i64>, wedged: bool, rejected: bool, dropped: bool) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorChain {
            return;
        }
        // Behind the link that is waiting: a queue or volume edit that did not wait with it.
        let at = cmd_id.and_then(|id| m.chain.links.iter().position(|link| link.t_cmd == id)).unwrap_or(0);
        if wedged {
            m.chain.wedged = true;
        } else if !m.chain.links.is_empty() {
            let link = m.chain.links.remove(at);
            let cid = cmd_id.unwrap_or(link.t_cmd);
            if (1..=3).contains(&cid) {
                m.chain.cmd_state[(cid - 1) as usize] = if dropped { "dropped" } else { "ran" };
            }
            m.chain.rejected = rejected;
        }
        let step = ChainStep {
            t_action: if at == 0 { "RunLink" } else { "RunMeanwhile" },
            t_rejected: m.chain.rejected,
            t_links: m.chain.links.clone(),
            t_cmdState: m.chain.cmd_state,
            t_userEnqueued: m.chain.user_enqueued,
            t_intEnqueued: m.chain.int_enqueued,
            t_wedged: m.chain.wedged,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_set_queue(&self, view: &StateView) {
        let mut m = self.inner.lock();
        match m.spec {
            SpecKind::CoordinatorHandoff => {
                if !m.handoff.initial_qids.is_empty() {
                    return;
                }
                for (i, item) in view.queue.items.iter().enumerate() {
                    let id = (i + 1) as i64;
                    m.handoff.initial_qids.push(item.queue_id.clone());
                    m.handoff.qid_to_id.insert(item.queue_id.clone(), id);
                }
                if view.queue.items.len() == 3 && view.lease.is_none() && view.status == PlaybackStatus::Stopped {
                    let step = build_handoff_step(&m, view, "Init", 0, 0, false);
                    push_step(&mut m.steps, &step);
                }
            }
            SpecKind::CoordinatorLease => {
                m.lease.qid_to_item.clear();
                for (i, item) in view.queue.items.iter().enumerate() {
                    let name = match i {
                        0 => "i1",
                        1 => "i2",
                        _ => "none",
                    };
                    if name != "none" {
                        m.lease.qid_to_item.insert(item.queue_id.clone(), name);
                    }
                }
            }
            SpecKind::CoordinatorRestore | SpecKind::CoordinatorChain => {}
        }
    }

    pub fn on_handoff_user_start(&self, queue_id: &Arc<str>, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        let Some(&idx) = m.handoff.qid_to_id.get(queue_id) else { return };
        m.handoff.user_starts += 1;
        m.handoff.start_queue.push(TraceStartReq { t_idx: idx, t_advance: false, t_gen: 0, t_endedQid: 0 });
        let step = build_handoff_step(&m, view, "UserStart", idx, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_enqueue_advance_link(&self, generation_id: i64, ended_qid: &Arc<str>) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        let eid = m.handoff.qid_to_id.get(ended_qid).copied().unwrap_or(9);
        m.handoff.start_queue.push(TraceStartReq { t_idx: 0, t_advance: true, t_gen: generation_id, t_endedQid: eid });
    }

    pub fn on_handoff_begin_start(&self, is_user_or_advance_pop: bool, enter_prepare: Option<BeginPrepareInfo<'_>>, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        if is_user_or_advance_pop && !m.handoff.start_queue.is_empty() {
            m.handoff.start_queue.remove(0);
        }
        if let Some((advance, issue_gen, _item_qid, route, prev_idx_vec, ended_qid)) = enter_prepare {
            let target_id = view
                .queue
                .items
                .get(usize::try_from(view.queue.current_index).unwrap_or(usize::MAX))
                .and_then(|it| m.handoff.qid_to_id.get(&it.queue_id).copied())
                .unwrap_or(0);
            let prev_id = if prev_idx_vec < 0 {
                -1
            } else {
                // Note: item at prev_idx might be before QueueRemove or unchanged since 3-item Handoff only removes non-live items
                view.queue
                    .items
                    .get(prev_idx_vec as usize)
                    .and_then(|it| m.handoff.qid_to_id.get(&it.queue_id).copied())
                    .or_else(|| m.handoff.initial_qids.get(prev_idx_vec as usize).and_then(|q| m.handoff.qid_to_id.get(q).copied()))
                    .unwrap_or(-1)
            };
            let eid = ended_qid.and_then(|q| m.handoff.qid_to_id.get(q).copied()).unwrap_or(0);
            m.handoff.si = TraceSiVal {
                t_phase: "prepare",
                t_idx: target_id,
                t_advance: advance,
                t_issueGen: issue_gen,
                t_cand: view.generation,
                t_route: route_str(route),
                t_prevIdx: prev_id,
                t_endedQid: eid,
                t_outgoing: "none",
                t_stoppedOut: false,
            };
        }
        let step = build_handoff_step(&m, view, "BeginStart", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_prepare_resolve(&self, outgoing: Option<RouteId>, failed: bool, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        if failed {
            m.handoff.si.t_phase = "failed";
        } else if let Some(out) = outgoing {
            m.handoff.si.t_phase = "stopout";
            m.handoff.si.t_outgoing = route_str(out);
        } else {
            m.handoff.si.t_phase = "commit";
            m.handoff.si.t_outgoing = "none";
        }
        let step = build_handoff_step(&m, view, "PrepareResolve", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_fail_settle(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        m.handoff.si = TraceSiVal::default();
        let step = build_handoff_step(&m, view, "FailSettle", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_stopout_resolve(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        m.handoff.si.t_phase = "commit";
        m.handoff.si.t_stoppedOut = true;
        let step = build_handoff_step(&m, view, "StopOutResolve", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_commit_lease(&self, has_outgoing: bool, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec == SpecKind::CoordinatorLease {
            if let Some(lease) = &view.lease {
                let q = m.lease.qid_to_item.get(&lease.queue_id).copied().unwrap_or("none");
                let r = route_str(lease.route);
                m.lease.pos_gen = 0;
                m.lease.adv_gen = 0;
                m.lease.adv_count = 0;
                m.lease.ended_seen.clear();
                let step = LeaseStep {
                    t_action: "Mint",
                    t_arg_g: 0,
                    t_arg_r: r,
                    t_arg_q: q,
                    t_gen: view.generation,
                    t_lease: LeaseSpecLeaseVal { t_g: lease.generation_id, t_route: r, t_qid: q },
                    t_posGen: m.lease.pos_gen,
                    t_advGen: m.lease.adv_gen,
                    t_advCount: m.lease.adv_count,
                    t_endedSeen: m.lease.ended_seen.clone(),
                    t_current: m.lease.current,
                };
                push_step(&mut m.steps, &step);
            }
            return;
        }
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        m.handoff.si.t_phase = if has_outgoing { "resile" } else { "play" };
        let step = build_handoff_step(&m, view, "CommitLease", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_resile_resolve(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        m.handoff.si.t_phase = "play";
        let step = build_handoff_step(&m, view, "ResilenceResolve", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_play_resolve(&self, issued_pf: Option<(&Arc<str>, i64, RouteId)>, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        m.handoff.si = TraceSiVal::default();
        if let Some((qid, gen_id, route)) = issued_pf {
            let id = m.handoff.qid_to_id.get(qid).copied().unwrap_or(0);
            if id != 0 {
                m.handoff.in_flight.push(TracePfVal { t_qid: id, t_gen: gen_id, t_route: route_str(route) });
            }
        }
        let step = build_handoff_step(&m, view, "PlayResolve", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_overtaken(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        m.handoff.si = TraceSiVal::default();
        let step = build_handoff_step(&m, view, "Overtaken", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_prefetch_resolve(&self, qid: &Arc<str>, gen_id: i64, route: RouteId, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        let id = m.handoff.qid_to_id.get(qid).copied().unwrap_or(0);
        let r = route_str(route);
        if let Some(pos) = m.handoff.in_flight.iter().position(|op| op.t_qid == id && op.t_gen == gen_id && op.t_route == r) {
            m.handoff.in_flight.remove(pos);
        }
        let step = build_handoff_step(&m, view, "PrefetchResolve", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_engine_ended(&self, resolved: bool, continues_pair: bool, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        if continues_pair {
            m.handoff.paired_ended_pending = true;
            return;
        }
        let step = build_handoff_step(&m, view, "EngineEnded", 0, 0, resolved);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_engine_started(&self, promoted_to: Option<PromotedInfo<'_>>, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        if let Some((qid, issued_pf)) = promoted_to {
            let resolved = std::mem::take(&mut m.handoff.paired_ended_pending);
            let q = m.handoff.qid_to_id.get(qid).copied().unwrap_or(9);
            if let Some((pq, gen_id, route)) = issued_pf {
                let id = m.handoff.qid_to_id.get(pq).copied().unwrap_or(0);
                if id != 0 {
                    m.handoff.in_flight.push(TracePfVal { t_qid: id, t_gen: gen_id, t_route: route_str(route) });
                }
            }
            let step = build_handoff_step(&m, view, "EnginePromoted", 0, q, resolved);
            push_step(&mut m.steps, &step);
        } else {
            let step = build_handoff_step(&m, view, "EngineStarted", 0, 0, false);
            push_step(&mut m.steps, &step);
        }
    }

    pub fn on_handoff_timer_fire(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        let step = build_handoff_step(&m, view, "TimerFire", 0, 0, false);
        push_step(&mut m.steps, &step);
    }

    pub fn on_handoff_queue_remove(&self, removed_qids: &[Arc<str>], view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorHandoff {
            return;
        }
        let mut last = 0;
        for q in removed_qids {
            if let Some(&id) = m.handoff.qid_to_id.get(q) {
                m.handoff.removed.insert(id);
                last = id;
            }
        }
        if last != 0 {
            let step = build_handoff_step(&m, view, "QueueRemove", last, 0, false);
            push_step(&mut m.steps, &step);
        }
    }

    pub fn on_lease_stop(&self, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorLease {
            return;
        }
        let step = LeaseStep {
            t_action: "Stop",
            t_arg_g: 0,
            t_arg_r: "none",
            t_arg_q: "none",
            t_gen: view.generation,
            t_lease: LeaseSpecLeaseVal { t_g: 0, t_route: "none", t_qid: "none" },
            t_posGen: m.lease.pos_gen,
            t_advGen: m.lease.adv_gen,
            t_advCount: m.lease.adv_count,
            t_endedSeen: m.lease.ended_seen.clone(),
            t_current: m.lease.current,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_lease_position_event(&self, g: i64, route: RouteId, accepted: bool, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorLease {
            return;
        }
        if accepted {
            m.lease.pos_gen = g;
        }
        let lease_val = view.lease.as_ref().map_or(LeaseSpecLeaseVal { t_g: 0, t_route: "none", t_qid: "none" }, |l| LeaseSpecLeaseVal {
            t_g: l.generation_id,
            t_route: route_str(l.route),
            t_qid: m.lease.qid_to_item.get(&l.queue_id).copied().unwrap_or("none"),
        });
        let step = LeaseStep {
            t_action: "PositionEvent",
            t_arg_g: g,
            t_arg_r: route_str(route),
            t_arg_q: "i1",
            t_gen: view.generation,
            t_lease: lease_val,
            t_posGen: m.lease.pos_gen,
            t_advGen: m.lease.adv_gen,
            t_advCount: m.lease.adv_count,
            t_endedSeen: m.lease.ended_seen.clone(),
            t_current: m.lease.current,
        };
        push_step(&mut m.steps, &step);
    }

    pub fn on_lease_ended_event(&self, g: i64, route: RouteId, event_qid: Option<&Arc<str>>, accepted: bool, view: &StateView) {
        let mut m = self.inner.lock();
        if m.spec != SpecKind::CoordinatorLease {
            return;
        }
        let q_arg = event_qid.and_then(|q| m.lease.qid_to_item.get(q).copied()).unwrap_or("i1");
        if accepted {
            m.lease.adv_gen = g;
            m.lease.adv_count += 1;
            if !m.lease.ended_seen.iter().any(|e| e.t_g == g && e.t_q == q_arg) {
                m.lease.ended_seen.push(LeaseEndedEntry { t_g: g, t_q: q_arg });
            }
            m.lease.current = if m.lease.current < 2 { m.lease.current + 1 } else { 1 };
        }
        let lease_val = view.lease.as_ref().map_or(LeaseSpecLeaseVal { t_g: 0, t_route: "none", t_qid: "none" }, |l| LeaseSpecLeaseVal {
            t_g: l.generation_id,
            t_route: route_str(l.route),
            t_qid: m.lease.qid_to_item.get(&l.queue_id).copied().unwrap_or("none"),
        });
        let step = LeaseStep {
            t_action: "EndedEvent",
            t_arg_g: g,
            t_arg_r: route_str(route),
            t_arg_q: q_arg,
            t_gen: view.generation,
            t_lease: lease_val,
            t_posGen: m.lease.pos_gen,
            t_advGen: m.lease.adv_gen,
            t_advCount: m.lease.adv_count,
            t_endedSeen: m.lease.ended_seen.clone(),
            t_current: m.lease.current,
        };
        push_step(&mut m.steps, &step);
    }
}

fn build_handoff_step(m: &Mirror, view: &StateView, action: &'static str, arg_i: i64, arg_q: i64, arg_resolved: bool) -> HandoffStep {
    let map_qid = |q: &Arc<str>| m.handoff.qid_to_id.get(q).copied().unwrap_or(9);
    let lease = match &view.lease {
        None => TraceLeaseVal::default(),
        Some(l) => TraceLeaseVal { t_g: l.generation_id, t_route: route_str(l.route), t_qid: map_qid(&l.queue_id) },
    };
    let current_index =
        usize::try_from(view.queue.current_index).ok().and_then(|idx| view.queue.items.get(idx)).map_or(-1, |it| map_qid(&it.queue_id));
    let active = if view.has_active_adapter { view.active_route.map_or("none", route_str) } else { "none" };
    let s_local = m.sounding_probe.as_ref().is_some_and(|p| p(RouteId::Local));
    let s_yt = m.sounding_probe.as_ref().is_some_and(|p| p(RouteId::YoutubeMusic));
    let pf = match (&view.pending_prefetch, view.pending_prefetch_meta) {
        (Some(q), Some((g, r))) => TracePfVal { t_qid: map_qid(q), t_gen: g, t_route: route_str(r) },
        (Some(q), None) => TracePfVal { t_qid: map_qid(q), t_gen: 0, t_route: active },
        _ => TracePfVal::default(),
    };
    let armed_qid = view.armed_qid.as_ref().map_or(0, map_qid);
    let handled_ended: BTreeSet<[i64; 2]> = view.handled_ended.iter().map(|(g, q)| [*g, map_qid(q)]).collect();

    // Recompute TLA+ `succ` vector for items 1, 2, 3 from remaining items in view.queue
    let mut next_by_id: BTreeMap<i64, i64> = BTreeMap::new();
    let live_ids: Vec<i64> = view.queue.items.iter().filter_map(|it| m.handoff.qid_to_id.get(&it.queue_id).copied()).collect();
    for pair in live_ids.windows(2) {
        next_by_id.insert(pair[0], pair[1]);
    }
    if let Some(&last) = live_ids.last() {
        next_by_id.insert(last, 0);
    }
    let succ = [*next_by_id.get(&1).unwrap_or(&0), *next_by_id.get(&2).unwrap_or(&0), *next_by_id.get(&3).unwrap_or(&0)];

    HandoffStep {
        t_action: action,
        t_arg_i: arg_i,
        t_arg_q: arg_q,
        t_arg_resolved: arg_resolved,
        t_gen: view.generation,
        t_lease: lease,
        t_status: status_str(view.status),
        t_currentIndex: current_index,
        t_active: active,
        t_sLocal: s_local,
        t_sYt: s_yt,
        t_pf: pf,
        t_inFlight: m.handoff.in_flight.clone(),
        t_armedGen: if armed_qid == 0 { 0 } else { view.armed_gen },
        t_armedQid: armed_qid,
        t_si: m.handoff.si.clone(),
        t_startQueue: m.handoff.start_queue.clone(),
        t_userStarts: m.handoff.user_starts,
        t_handledEnded: handled_ended.into_iter().collect(),
        t_succ: succ,
        t_removed: m.handoff.removed.iter().copied().collect(),
    }
}
