---- MODULE CoordinatorHandoff ----
(***************************************************************************)
(* Models the handoff + promotion protocol of coordinator.ts:              *)
(*                                                                         *)
(*   startItem:  mint lease -> prepare incoming -> stop outgoing ->        *)
(*               commit lease -> re-silence outgoing (cross-route) ->      *)
(*               play incoming -> issue prefetch                           *)
(*                                                                         *)
(*   events:     paired end/start -> adopt the engine's committed successor *)
(*               resolved end    -> queue advance for the ended item       *)
(*               unresolved end  -> allow a promotion window if armed      *)
(*               `started`       -> adopt engine self-promotion           *)
(*               timer fire   -> queue the advance link (gen+qid check)    *)
(*                                                                         *)
(* Queue is fixed: 3 items, routes local/local/yt, repeat off.             *)
(*                                                                         *)
(* Constants pick the code shape under test:                               *)
(*  - PrefetchGuarded TRUE  = pendingPrefetch is written only when the     *)
(*    resolved prefetch still matches the live generation AND the current  *)
(*    successor (fixed code). FALSE = the buggy unconditional write.       *)
(*  - AdvanceGuarded TRUE   = a queued ended-advance re-checks the lease's *)
(*    (generation, queueId) when the link runs, before touching promotion  *)
(*    state (fixed code). FALSE = buggy code: a stale advance plays over   *)
(*    the user's chosen track.                                             *)
(*                                                                         *)
(* Properties:                                                             *)
(*  - SingleAudible: at most one route sounds — excluding per-route        *)
(*    reported stop failures and the awaited resile phase itself.          *)
(*  - StopBeforePlay: incoming play is only attempted after the outgoing   *)
(*    stop was attempted (when there is an outgoing engine).               *)
(*  - PrepareFailRollback: a failed prepare restores the index the         *)
(*    surviving lease names (not a remembered index).                      *)
(*  - PendingPrefetchSound: pendingPrefetch always names the successor     *)
(*    of the CURRENT item under the CURRENT generation.                    *)
(*  - NoStaleAdvance: an ended-driven advance never issues a real play     *)
(*    over a lease minted after it was queued.                             *)
(*  - NoMovedAdvance: an advance never runs a real start while the lease   *)
(*    names a different item than the track that ended — generation alone  *)
(*    cannot see a same-generation promotion.                              *)
(*  - AdvanceTargetSound: an advance that reaches a real play targets the  *)
(*    successor of the ENDED item, not a provisional index baked at        *)
(*    event time.                                                          *)
(*  - PlayingLeaseSound: settled and playing ⇒ the lease names the         *)
(*    current item or a known-foreign promotion (warn path).               *)
(*  - PlayingMeansSounding: settled and playing ⇒ a live lease whose       *)
(*    engine is sounding, or an advance is owed/armed/queued.              *)
(*  - StartCompletes / AdvanceTerminates (liveness).                       *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, TLC

CONSTANTS
    MaxGen,           \* bound on generation ids
    MaxSteps,         \* bounded exploration: total actions per behavior
    MaxStarts,        \* bound on user-initiated starts
    PrefetchGuarded,  \* TRUE = fixed prefetch write guard
    AdvanceGuarded    \* TRUE = fixed stale-advance guard

Items == 1..3
ItemRoute == [i \in Items |-> IF i = 3 THEN "yt" ELSE "local"]
\* The queue's successor relation starts as the linear chain and is a
\* VARIABLE: QueueRemove can unlink an item behind a queued advance.
InitSucc == [i \in Items |-> IF i < 3 THEN i + 1 ELSE 0]  \* 0 = no successor

Routes == {"local", "yt"}
Gens == 1..MaxGen
NoLease == [g |-> 0, route |-> "none", qid |-> 0]
NoPf == [qid |-> 0, gen |-> 0, route |-> "none"]

VARIABLES
    generation,
    lease,          \* NoLease or [g |-> Gens, route |-> Routes, qid |-> Items+foreign]
    status,         \* "stopped" | "loading" | "playing" | "error" | "paused"
    currentIndex,   \* -1 or an item index
    active,         \* "none" or Routes (activeAdapter)
    sounding,       \* Routes -> BOOLEAN (engine actually audible)
    pendingPrefetch,\* NoPf or [qid, gen, route] — belief about installed prefetch
    inFlight,       \* issued prefetch calls awaiting resolution {recs}
    armedGen,       \* the 600ms promotion window: ended lease's gen (0 = off)
    armedQid,       \* and the ended item's queueId
    si,             \* the in-flight startItem record
    startQueue,     \* chain links waiting to run: <<[idx, advance, gen]>>
    userStarts,
    handledEnded,   \* dedupe set of <<gen, qid>>
    advanceDue,     \* an ended obligated an advance that hasn't completed
    stoppedBad,     \* routes whose stop teardown failure was reported
    staleStomp,     \* a stale advance link issued a real play — bug flag
    movedAdvance,   \* an advance ran a real start while the lease names a
                    \* different item than the ended track — bug flag
    succ,           \* queue successor relation — QueueRemove mutates it
    removed,        \* items unlinked from the queue
    stepCount       \* actions taken (bounded exploration)

vars == <<generation, lease, status, currentIndex, active, sounding,
          pendingPrefetch, inFlight, armedGen, armedQid, si, startQueue,
          userStarts, handledEnded,
          advanceDue, stoppedBad, staleStomp, movedAdvance, succ, removed,
          stepCount>>

\* successor of an item under the CURRENT queue (0 if foreign/removed/tail)
SuccOf(i) == IF i \in Items THEN succ[i] ELSE 0

InitSi ==
    [phase |-> "idle", idx |-> 0, advance |-> FALSE, issueGen |-> 0,
     cand |-> 0, route |-> "none", prevIdx |-> 0, prevLease |-> NoLease,
     endedQid |-> 0, outgoing |-> "none", stoppedOut |-> FALSE, stale |-> FALSE]

Init ==
    /\ succ = InitSucc
    /\ removed = {}
    /\ generation = 0
    /\ lease = NoLease
    /\ status = "stopped"
    /\ currentIndex = -1
    /\ active = "none"
    /\ sounding = [r \in Routes |-> FALSE]
    /\ pendingPrefetch = NoPf
    /\ inFlight = {}
    /\ armedGen = 0
    /\ armedQid = 0
    /\ si = InitSi
    /\ startQueue = <<>>
    /\ userStarts = 0
    /\ handledEnded = {}
    /\ advanceDue = FALSE
    /\ stoppedBad = {}
    /\ staleStomp = FALSE
    /\ movedAdvance = FALSE
    /\ stepCount = 0

HasLease == lease.g > 0
Gated(g, r) == HasLease /\ g = lease.g /\ r = lease.route

\* -------------------------------------------------------------------------
\* User / chain side
\* -------------------------------------------------------------------------

\* A user start command appends a link; advance=FALSE, issueGen=0 (user
\* intent is never stale).
UserStart(i) ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ userStarts < MaxStarts
    /\ Len(startQueue) < 3
    /\ i \in Items \ removed
    /\ startQueue' = Append(startQueue, [idx |-> i, advance |-> FALSE, gen |-> 0,
                                         endedQid |-> 0])
    /\ userStarts' = userStarts + 1
    /\ UNCHANGED <<generation, lease, status, currentIndex, active, sounding,
                   pendingPrefetch, inFlight, armedGen, armedQid, si, handledEnded,
                   advanceDue, stoppedBad, staleStomp, movedAdvance, succ, removed>>

\* startItem head: clearPromotionWait + pendingPrefetch := null, then the
\* stale-advance check (fixed code only), the advance-promotion branch, or
\* the lease mint.
BeginStart ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "idle"
    /\ startQueue /= <<>>
    /\ LET req == Head(startQueue)
            \* ended-advance links carry the ENDED item's id; the target is
            \* recomputed at run time — a rolled-back provisional index
            \* must not redirect the advance (finding: prepare-fail + ended)
            target == IF req.endedQid /= 0 THEN succ[req.endedQid] ELSE req.idx
            staleLink == req.advance /\ req.endedQid /= 0
                         /\ (req.gen /= lease.g \/ req.endedQid /= lease.qid)
            dueLeft == (armedGen /= 0)
                \/ \E i \in DOMAIN Tail(startQueue) : Tail(startQueue)[i].advance IN
        /\ startQueue' = Tail(startQueue)
        /\ IF /\ AdvanceGuarded /\ staleLink
              THEN \* stale advance link: the lease no longer names
                   \* the ended track — skipped by the run-time check
                   \* inside the chain task, BEFORE startItem: the
                   \* promotion state must NOT be cleared here.
                   /\ si' = si
                   /\ advanceDue' = dueLeft
                   /\ UNCHANGED <<generation, lease, status, currentIndex,
                                  active, sounding, pendingPrefetch,
                                  armedGen, armedQid, inFlight,
                                  handledEnded, stoppedBad, staleStomp, movedAdvance, succ, removed>>
           ELSE IF req.endedQid /= 0 /\ req.endedQid \in removed
              THEN \* the ended item itself left the queue — the code's
                   \* findIndex fails and the link resolves; the foreign
                   \* lease keeps its self-advance semantics
                   /\ si' = si
                   /\ advanceDue' = dueLeft
                   /\ UNCHANGED <<generation, lease, status, currentIndex,
                                  active, sounding, pendingPrefetch,
                                  armedGen, armedQid, inFlight,
                                  handledEnded, stoppedBad, staleStomp, movedAdvance, succ, removed>>
           ELSE IF target = 0
              THEN \* the ended item has no successor when the link runs —
                   \* the session stops; the lease dies with the output
                   \* (same teardown as the event-time no-successor path),
                   \* and the adapter is told to stop — a resurrected
                   \* engine must not out-sound the session
                   /\ status' = "stopped"
                   /\ sounding' = [sounding EXCEPT ![lease.route] = FALSE]
                   /\ lease' = NoLease
                   /\ active' = "none"
                   /\ si' = si
                   /\ advanceDue' = dueLeft
                   /\ UNCHANGED <<generation, currentIndex,
                                  pendingPrefetch, armedGen, armedQid,
                                  inFlight, handledEnded,
                                  stoppedBad, staleStomp, movedAdvance, succ, removed>>
           ELSE /\ armedGen' = 0    \* startItem: clearPromotionWait
                         /\ armedQid' = 0
                         /\ pendingPrefetch' = NoPf
                         \* real start: mint a candidate lease
                         /\ movedAdvance' = (movedAdvance \/
                                      (req.advance /\ req.endedQid /= 0
                                       /\ req.endedQid /= lease.qid))
                         /\ generation < MaxGen
                         /\ generation' = generation + 1
                         /\ si' = [phase |-> "prepare", idx |-> target,
                                             advance |-> req.advance,
                                             issueGen |-> req.gen,
                                             cand |-> generation + 1,
                                             route |-> ItemRoute[target],
                                             prevIdx |-> currentIndex,
                                             prevLease |-> lease,
                                             endedQid |-> req.endedQid,
                                             outgoing |-> "none",
                                             stoppedOut |-> FALSE,
                                             stale |-> staleLink]
                         /\ currentIndex' = target
                         /\ status' = "loading"
                         /\ advanceDue' = dueLeft
                         /\ UNCHANGED <<lease, active, sounding,
                                                  inFlight, handledEnded,
                                                  stoppedBad, staleStomp, succ, removed>>
    /\ UNCHANGED <<userStarts, succ, removed>>

\* adapter.prepare resolves: continue to teardown or roll back.
PrepareResolve ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "prepare"
    /\ \/ \* ok — decide whether there is an outgoing engine to silence
          /\ LET out == IF active /= "none" /\ active /= si.route /\ HasLease
                          THEN active ELSE "none" IN
               /\ si' = [si EXCEPT !.phase = IF out = "none" THEN "commit" ELSE "stopout",
                                   !.outgoing = out]
          /\ UNCHANGED <<generation, lease, status, currentIndex, active,
                         sounding, pendingPrefetch, inFlight, armedGen, armedQid,
                         startQueue, userStarts, handledEnded, advanceDue,
                         stoppedBad, staleStomp, movedAdvance, succ, removed>>
       \/ \* failed — restore index to whatever the lease names: if a
          \* self-promotion interleaved during prepare, the engine's truth
          \* wins; otherwise this equals the remembered previous index.
          /\ currentIndex' = IF lease.qid \in Items THEN lease.qid
                             ELSE IF si.prevIdx \in removed THEN currentIndex
                             ELSE si.prevIdx
          /\ status' = "error"
          /\ si' = [si EXCEPT !.phase = "failed"]
          /\ advanceDue' = FALSE
          /\ UNCHANGED <<generation, lease, active, sounding, pendingPrefetch,
                         inFlight, armedGen, armedQid, startQueue, userStarts,
                         handledEnded, stoppedBad, staleStomp, movedAdvance, succ, removed>>

FailSettle == \* a failed start leaves the link; si returns to idle
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "failed"
    /\ si' = InitSi
    /\ UNCHANGED <<generation, lease, status, currentIndex, active, sounding,
                   pendingPrefetch, inFlight, armedGen, armedQid, startQueue,
                   userStarts, handledEnded, advanceDue, stoppedBad,
                   staleStomp, movedAdvance, succ, removed>>

\* outgoing.stop resolves: confirmed silent, or reported failure — the
\* handoff continues either way (deliberate).
StopOutResolve ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "stopout"
    /\ \/ \* silenced — also clears the route's failure exemption
          /\ sounding' = [sounding EXCEPT ![si.outgoing] = FALSE]
          /\ active' = "none"
          /\ stoppedBad' = stoppedBad \ {si.outgoing}
       \/ \* teardown failure is reported per-route but cannot wedge
          \* the handoff
          /\ stoppedBad' = stoppedBad \cup {si.outgoing}
          /\ UNCHANGED <<sounding, active, succ, removed>>
    /\ si' = [si EXCEPT !.phase = "commit", !.stoppedOut = TRUE]
    /\ UNCHANGED <<generation, lease, status, currentIndex, pendingPrefetch,
                   inFlight, armedGen, armedQid, startQueue, userStarts, handledEnded,
                   advanceDue, staleStomp, movedAdvance, succ, removed>>

\* The lease commit: handledEnded cleared, the candidate lease becomes
\* live, and (in the fixed code) the outgoing engine is re-silenced — a
\* self-promotion or late started from the just-stopped engine can
\* resurrect it during the earlier awaits, and the commit owns silence.
\* From this step the gate accepts the NEW generation.
CommitLease ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "commit"
    /\ lease' = [g |-> si.cand, route |-> si.route, qid |-> si.idx]
    /\ handledEnded' = {}
    \* re-assert intent: a self-promotion interleaving during the earlier
    \* awaits may have moved currentIndex — the committed item wins
    /\ currentIndex' = si.idx
    \* cross-route: the stopped outgoing may have resurrected (a
    \* self-promotion or late started during the awaits) — the re-stop is
    \* awaited before the incoming play
    /\ si' = [si EXCEPT !.phase = IF si.outgoing = "none" THEN "play" ELSE "resile"]
    /\ UNCHANGED <<generation, status, active, sounding, pendingPrefetch,
                   inFlight, armedGen, armedQid, startQueue, userStarts,
                   advanceDue, stoppedBad,
                   staleStomp, movedAdvance, succ, removed>>

\* The awaited re-silence of the outgoing engine: succeeds silently, or
\* fails and is reported per-route — the handoff continues either way.
ResilenceResolve ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "resile"
    /\ \/ \* the re-stop silences only the outgoing route — and clears its
          \* reported-failure exemption (a later successful stop proves the
          \* engine responds again)
          /\ sounding' = [sounding EXCEPT ![si.outgoing] = FALSE]
          /\ stoppedBad' = stoppedBad \ {si.outgoing}
       \/ /\ stoppedBad' = stoppedBad \cup {si.outgoing}
          /\ UNCHANGED <<sounding, succ, removed>>
    /\ si' = [si EXCEPT !.phase = "play"]
    /\ UNCHANGED <<generation, lease, status, currentIndex, active,
                   pendingPrefetch, inFlight, armedGen, armedQid, startQueue,
                   userStarts, handledEnded, advanceDue, staleStomp, movedAdvance, succ, removed>>

\* setFidelityMode + setVolume + play resolve: mark the adapter active and
\* issue the successor prefetch, or fail into cleanup + error.
PlayResolve ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "play"
    /\ \/ \* resolved — but only wins if the committed lease still stands:
          \* an `ended` during the play await can tear the session down; a
          \* stale resolve must not claim playback over it.
          IF lease.g = si.cand
          THEN /\ active' = si.route
               /\ sounding' = [sounding EXCEPT ![si.route] = TRUE]
               /\ status' = "playing"
               /\ staleStomp' = (staleStomp \/ si.stale)
               /\ UNCHANGED <<movedAdvance, succ, removed>>
               /\ advanceDue' = FALSE
               /\ si' = InitSi
               /\ \* issue successor prefetch when it shares the route
                  IF /\ succ[si.idx] /= 0
                     /\ ItemRoute[succ[si.idx]] = si.route
                     /\ Cardinality(inFlight) < 1
                    THEN inFlight' = inFlight \cup
                                      {[qid |-> succ[si.idx], gen |-> si.cand,
                                        route |-> si.route]}
                    ELSE UNCHANGED <<inFlight, succ, removed>>
               /\ UNCHANGED <<generation, lease, currentIndex,
                              pendingPrefetch, armedGen, armedQid, startQueue,
                              userStarts, handledEnded, stoppedBad, succ, removed>>
          ELSE \* stale resolve: silence the detached item, claim nothing
               /\ sounding' = [sounding EXCEPT ![si.route] = FALSE]
               /\ si' = InitSi
               /\ UNCHANGED <<generation, lease, status, currentIndex,
                              active, pendingPrefetch, inFlight, armedGen, armedQid,
                              startQueue, userStarts, handledEnded,
                              advanceDue, stoppedBad,
                              staleStomp, movedAdvance, succ, removed>>
       \/ \* failed — cleanup stop owns silence, error reported, and the
          \* lease is RELEASED: the gate dies with the attempt so a late
          \* `started` can't resurrect "playing" over the error.
          /\ sounding' = [sounding EXCEPT ![si.route] = FALSE]
          /\ status' = "error"
          /\ lease' = NoLease
          /\ active' = "none"
          /\ si' = InitSi
          /\ advanceDue' = FALSE
          /\ UNCHANGED <<generation, currentIndex,
                         pendingPrefetch, inFlight, armedGen, armedQid, startQueue,
                         userStarts, handledEnded, stoppedBad,
                         staleStomp, movedAdvance, succ, removed>>

\* A newer user command waits behind a start that is still loading: the
\* start is given up. Everything it or the session before it may sound is
\* stopped, the lease is released, and the waiting command starts its own
\* song. (native/crates/coordinator only: coordinator.ts lets the start
\* finish first, which is the same model without this action.)
Overtaken ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase \in {"prepare", "play"}
    /\ \E i \in DOMAIN startQueue : ~startQueue[i].advance
    /\ LET touched == {lease.route, active} \cup
                       (IF si.phase = "play" THEN {si.route} ELSE {})
       IN \/ /\ sounding' = [r \in Routes |-> IF r \in touched THEN FALSE ELSE sounding[r]]
             /\ stoppedBad' = stoppedBad \ touched
          \/ \* teardown failure is reported per-route and cannot wedge the next start
             /\ stoppedBad' = stoppedBad \cup (touched \cap Routes)
             /\ UNCHANGED sounding
    /\ lease' = NoLease
    /\ active' = "none"
    /\ status' = "loading"
    /\ pendingPrefetch' = NoPf
    /\ armedGen' = 0
    /\ armedQid' = 0
    /\ si' = InitSi
    /\ advanceDue' = (\E i \in DOMAIN startQueue : startQueue[i].advance)
    /\ UNCHANGED <<generation, currentIndex, inFlight, startQueue, userStarts,
                   handledEnded, staleStomp, movedAdvance, succ, removed>>

\* -------------------------------------------------------------------------
\* Environment: adapter events, promotion timer, prefetch resolution
\* -------------------------------------------------------------------------

\* `ended` without a committed successor. A legacy/provider end can wait
\* for promotion; an explicit native end advances even with a prefetch ACK.
EngineEnded(resolved) ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase /= "failed"  \* the fail path is synchronous
    /\ HasLease
    /\ (~resolved \/ (lease.route = "local" /\ pendingPrefetch.qid /= 0))
    /\ sounding[lease.route]  \* only a sounding track can end
    /\ \E q \in {lease.qid} :
        /\ <<lease.g, q>> \notin handledEnded
        /\ handledEnded' = handledEnded \cup {<<lease.g, q>>}
        /\ sounding' = [sounding EXCEPT ![lease.route] = FALSE]
        /\ LET nxt == IF lease.qid \in Items THEN succ[lease.qid] ELSE 0 IN
            IF nxt = 0
            THEN /\ status' = "stopped"
                 /\ lease' = NoLease
                 /\ active' = "none"
                 /\ advanceDue' = FALSE
                 /\ UNCHANGED <<armedGen, armedQid, startQueue, succ, removed>>
            ELSE /\ IF (pendingPrefetch.qid /= 0 /\ ~resolved)
                      THEN /\ armedGen' = lease.g
                           /\ armedQid' = lease.qid
                           /\ advanceDue' = TRUE   \* armed window owes it
                           /\ UNCHANGED <<startQueue, succ, removed>>
                      ELSE /\ UNCHANGED <<armedGen, armedQid, succ, removed>>
                           /\ IF Len(startQueue) < 3
                                THEN /\ startQueue' = Append(startQueue,
                                        [idx |-> 0, advance |-> TRUE,
                                         gen |-> lease.g,
                                         endedQid |-> lease.qid])
                                     /\ advanceDue' = TRUE
                                ELSE /\ UNCHANGED <<startQueue, succ, removed>>
                                     \* bounded queue dropped the link —
                                     \* no obligation outstanding
                                     /\ advanceDue' = FALSE
                 /\ UNCHANGED <<status, lease, active, succ, removed>>
    /\ UNCHANGED <<generation, currentIndex, pendingPrefetch, inFlight, si,
                   userStarts, stoppedBad, staleStomp, movedAdvance, succ, removed>>

\* `started` for the loaded item — confirms playback. (Promoted starts are
\* EnginePromoted below.)
EngineStarted ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase /= "failed"  \* the fail path is synchronous
    /\ HasLease
    /\ ~sounding[lease.route]
    /\ status' = "playing"
    /\ sounding' = [sounding EXCEPT ![lease.route] = TRUE]
    /\ UNCHANGED <<generation, lease, currentIndex, active,
                   pendingPrefetch, inFlight, armedGen, armedQid, si, startQueue,
                   userStarts, handledEnded, advanceDue, stoppedBad,
                   staleStomp, movedAdvance, succ, removed>>

\* Engine self-promotion: a started whose queueId is not the lease's.
\* promoteTrack advances queue intent with no play call.
EnginePromoted(q, resolved) ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase /= "failed"  \* the fail path is synchronous
    /\ HasLease
    \* The native engine emits a paired end/start after committing the
    \* successor. The pair does not arm a fallback advance.
    /\ IF resolved
       THEN /\ lease.route = "local"
            /\ sounding[lease.route]
            /\ <<lease.g, lease.qid>> \notin handledEnded
            /\ handledEnded' = handledEnded \cup {<<lease.g, lease.qid>>}
       ELSE /\ (armedGen /= 0 \/ advanceDue \/ si.phase /= "idle")
            /\ UNCHANGED handledEnded
    /\ q \in Items \cup {9}   \* 9 = foreign queueId (warn path)
    /\ q /= lease.qid
    /\ (q = pendingPrefetch.qid \/ q = (IF currentIndex \in Items THEN succ[currentIndex] ELSE 0) \/ q = 9)
    /\ armedGen' = 0
        /\ armedQid' = 0
    /\ pendingPrefetch' = NoPf
    /\ advanceDue' = FALSE
    /\ sounding' = [sounding EXCEPT ![lease.route] = TRUE]
    /\ IF q \in Items
         THEN /\ currentIndex' = q
              /\ lease' = [lease EXCEPT !.qid = q]
              /\ status' = "playing"
              /\ \* re-prefetch the new successor on the same engine
                 IF /\ succ[q] /= 0
                    /\ ItemRoute[succ[q]] = lease.route
                    /\ Cardinality(inFlight) < 1
                   THEN inFlight' = inFlight \cup
                                     {[qid |-> succ[q], gen |-> lease.g,
                                       route |-> lease.route]}
                   ELSE UNCHANGED <<inFlight, succ, removed>>
         ELSE IF pendingPrefetch.qid /= 0
               THEN \* code fallback: unknown id + installed prefetch ⇒
                    \* promote the prefetched item
                    /\ currentIndex' = pendingPrefetch.qid
                    /\ lease' = [lease EXCEPT !.qid = pendingPrefetch.qid]
                    /\ status' = "playing"
                    /\ UNCHANGED <<inFlight, succ, removed>>
               ELSE /\ lease' = [lease EXCEPT !.qid = q]  \* warn path
                    /\ UNCHANGED <<currentIndex, status, inFlight, succ, removed>>
    /\ UNCHANGED <<generation, active, si, startQueue, userStarts,
                   stoppedBad, staleStomp, movedAdvance, succ, removed>>

\* Queue mutation: unlink a non-live item — the advance's target can
\* disappear between event and link-run (the reviewers' wedge scenario).
\* The live lease, the queue cursor, the armed window, and any installed
\* prefetch are out of bounds; user-baked link targets are kept valid so
\* the model's one divergence (index-baked user links) can't fire.
QueueRemove(i) ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase \in {"idle", "prepare", "play"}
    /\ i \in Items \ removed
    /\ i /= lease.qid
    /\ i /= currentIndex
    /\ i /= si.idx
    /\ i /= pendingPrefetch.qid
    /\ i /= armedQid
    /\ \A k \in DOMAIN startQueue :
         startQueue[k].advance \/ startQueue[k].idx /= i
    /\ removed' = removed \cup {i}
    /\ succ' = [j \in Items |-> IF j = i THEN 0
                                 ELSE IF succ[j] = i THEN succ[i]
                                 ELSE succ[j]]
    /\ UNCHANGED <<generation, lease, status, currentIndex, active, sounding,
                   pendingPrefetch, inFlight, armedGen, armedQid, si, startQueue,
                   userStarts, handledEnded, advanceDue, stoppedBad, staleStomp,
                   movedAdvance>>

\* The 600ms promotion window elapses without a self-promoted started:
\* queue the advance-promotion fallback for the CURRENT successor.
TimerFire ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase /= "failed"  \* the fail path is synchronous
    /\ armedGen /= 0
    /\ armedGen' = 0
    /\ armedQid' = 0
    /\ pendingPrefetch' = NoPf
    \* staleness checked at fire too: the lease must still name the ended
    \* track before an advance link is even queued. The timer's decision
    \* resolves the obligation — only already-queued advance links can
    \* keep it alive.
    /\ IF lease.g = armedGen /\ lease.qid = armedQid
         THEN IF Len(startQueue) < 3
                THEN startQueue' = Append(startQueue,
                        [idx |-> 0, advance |-> TRUE, gen |-> armedGen,
                         endedQid |-> armedQid])
                ELSE UNCHANGED <<startQueue, succ, removed>>
         ELSE UNCHANGED <<startQueue, succ, removed>>
    /\ advanceDue' = (\E i \in DOMAIN startQueue' : startQueue'[i].advance)
    /\ UNCHANGED <<generation, lease, status, currentIndex, active, sounding,
                   inFlight, si, userStarts, handledEnded, stoppedBad,
                   staleStomp, movedAdvance, succ, removed>>

\* A prefetch call resolves. The buggy code records it unconditionally;
\* the fix records it only while it still describes the live successor.
PrefetchResolve ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase /= "failed"  \* the fail path is synchronous
    /\ \E op \in inFlight :
        /\ inFlight' = inFlight \ {op}
        /\ IF PrefetchGuarded
             THEN IF /\ op.gen = generation
                     /\ op.qid = (IF currentIndex \in Items THEN succ[currentIndex] ELSE 0)
                     /\ op.route = active
                    THEN pendingPrefetch' = op
                    ELSE UNCHANGED <<pendingPrefetch, succ, removed>>
             ELSE pendingPrefetch' = op
    /\ UNCHANGED <<generation, lease, status, currentIndex, active, sounding,
                   armedGen, armedQid, si, startQueue, userStarts, handledEnded,
                   advanceDue,
                   stoppedBad, staleStomp, movedAdvance, succ, removed>>

\* Bound artifact: when generation ids are exhausted a queued link can
\* never mint — discard it so the checker can reach quiescence.
DropStart ==
    /\ stepCount < MaxSteps
    /\ stepCount' = stepCount + 1
    /\ si.phase = "idle"
    /\ startQueue /= <<>>
    /\ generation = MaxGen
    /\ startQueue' = Tail(startQueue)
    /\ advanceDue' = FALSE  \* the bound artifact abandons the obligation
    /\ UNCHANGED <<generation, lease, status, currentIndex, active, sounding,
                   pendingPrefetch, inFlight, armedGen, armedQid, si, userStarts,
                   handledEnded, stoppedBad, staleStomp, movedAdvance, succ, removed>>

\* Quiescent terminal: nothing pending on the coordinator side, user
\* commands exhausted, and either no lease is held or the engine has
\* nothing new to say (its ended is deduped and playback is confirmed).
Done ==
    \/ /\ stepCount = MaxSteps          \* bound reached — behavior truncated
       /\ UNCHANGED vars
    \/ \* coordinator-side quiescence: no pending obligations. The engine
       \* may still have events in flight — bounded runs may stop here.
       \* An empty queue (everything removed) is equally quiescent.
       /\ si.phase = "idle"
       /\ startQueue = <<>>
       /\ armedGen = 0
       /\ ~advanceDue
       /\ inFlight = {}
       /\ (userStarts = MaxStarts \/ Items \ removed = {})
       /\ UNCHANGED vars

Next ==
    \/ (\E i \in Items : UserStart(i))
    \/ DropStart \/ Done
    \/ BeginStart \/ PrepareResolve \/ FailSettle \/ StopOutResolve
    \/ CommitLease \/ ResilenceResolve \/ PlayResolve \/ Overtaken
    \/ EngineStarted
    \/ (\E resolved \in BOOLEAN : EngineEnded(resolved) \/ (\E q \in Items \cup {9} : EnginePromoted(q, resolved)))
    \/ TimerFire \/ PrefetchResolve \/ (\E i \in Items : QueueRemove(i))

FairActions ==
    /\ WF_vars(BeginStart)
    /\ WF_vars(PrepareResolve)
    /\ WF_vars(FailSettle)
    /\ WF_vars(StopOutResolve)
    /\ WF_vars(CommitLease)
    /\ WF_vars(ResilenceResolve)
    /\ WF_vars(PlayResolve)
    /\ WF_vars(TimerFire)
    /\ WF_vars(PrefetchResolve)
    /\ WF_vars(DropStart)

Spec == Init /\ [][Next]_vars /\ FairActions

\* -------------------------------------------------------------------------
\* Properties
\* -------------------------------------------------------------------------

\* At most one route sounds — excluding routes whose stop teardown
\* failure was reported (per-route), and the resile phase: while the
\* awaited re-stop of the outgoing engine is in flight, the incoming
\* engine may already report `started`. Any dual-sounding that survives
\* the phase is still a violation.
SingleAudible ==
    si.phase /= "resile" =>
        (Cardinality({r \in Routes : sounding[r]} \ stoppedBad) <= 1)

\* Incoming play is attempted only after outgoing teardown was attempted.
StopBeforePlay ==
    si.phase \in {"commit", "resile", "play"} => (si.outgoing = "none" \/ si.stoppedOut)

\* A failed prepare restores the index the (possibly re-pointed) lease
\* names. A self-promotion interleaving during prepare moves the lease to
\* the engine's real track — the rollback must follow it.
PrepareFailRollback ==
    si.phase = "failed" => (lease.qid \in Items => currentIndex = lease.qid)

\* pendingPrefetch always names the successor of the CURRENT item under the
\* CURRENT generation — the belief the ended handler and promoteTrack use.
PendingPrefetchSound ==
    pendingPrefetch.qid /= 0 =>
        (pendingPrefetch.qid = (IF currentIndex \in Items THEN succ[currentIndex] ELSE 0)
         /\ pendingPrefetch.gen = generation)

\* An ended-driven advance may advance a promotion but must never issue a
\* real play over a lease minted after it was queued.
NoStaleAdvance == ~staleStomp

\* An advance may not run a real start while the lease names a different
\* item than the track that ended — the generation alone cannot see a
\* same-generation promotion (finding: stale advance by gen-only check).
NoMovedAdvance == ~movedAdvance

\* While playing with no handoff in flight, the lease names the current
\* item — unless the engine promoted a foreign queueId (deliberate warn
\* path). Mid-startItem a started for the still-live old lease can set
\* status=playing while currentIndex already moved; that flicker is
\* transient and deliberate, so the check is scoped to settled states.
PlayingLeaseSound ==
    (status = "playing" /\ si.phase = "idle") =>
        (lease.qid = currentIndex \/ (HasLease /\ lease.qid \notin (Items \ removed)))

\* "playing" claims output: a live lease whose engine is actually
\* sounding — no phantom playback. Exception: the ended→advance window,
\* where the engine just went silent and an advance is owed or the
\* promotion window is armed (status stays "playing" by design until the
\* next start lands).
advancePending ==
    advanceDue \/ armedGen /= 0
    \/ \E i \in DOMAIN startQueue : startQueue[i].advance

PlayingMeansSounding ==
    (status = "playing" /\ si.phase = "idle") =>
        (HasLease /\ (sounding[lease.route] \/ advancePending))

\* "loading" with no start in flight is only the moment between giving one
\* up and the command that overtook it: it must still be in line. (The last
\* generation is the model's own bound, where DropStart discards links.)
LoadingMeansStarting ==
    (status = "loading" /\ si.phase = "idle" /\ generation < MaxGen) =>
        \E i \in DOMAIN startQueue : ~startQueue[i].advance

\* An ended-advance that reached a real play must target the successor of
\* the ENDED item — not a provisional index baked at event time.
AdvanceTargetSound ==
    si.phase \in {"prepare", "stopout", "commit", "resile", "play"} /\
    si.advance /\ si.endedQid /= 0 /\ si.endedQid \notin removed =>
        si.idx = succ[si.endedQid]

\* LIVENESS: a started handoff always settles — unless the exploration
\* bound truncated the behavior (bounded checking: a counterexample that
\* only fails at stepCount = MaxSteps says nothing about the code).
StartCompletes ==
    si.phase /= "idle" ~> (si.phase = "idle" \/ stepCount = MaxSteps)

\* LIVENESS: every ended-obligated advance resolves (advance, play, drop).
AdvanceTerminates == advanceDue ~> (~advanceDue \/ stepCount = MaxSteps)
====
