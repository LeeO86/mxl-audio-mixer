# mxl-audio-mixer — Specification

Status: Draft v0.3 (for implementation by Claude Code or Cursor in a new, empty repository)

Changelog:
- v0.2: NMOS comes from the shared Rust crate `mxl-nmos`, extracted from the Strom fork (§3.1). The extraction is milestone 0 (§19). NvNmos and nmos-cpp shims are no longer options.
- v0.3: lessons from running the sibling media functions on a Kubernetes MXL platform, October 2026:
  - MXL input timing and arrival lag (§4.2, §4.4); output commit size and stable flow ids (§4.3);
  - real-time rules for Kubernetes (§2, §18);
  - the shared preview contract for WebRTC monitoring and talkback (§10.1, §10.2, App. B.1);
  - operator-screen widgets (§12.6, App. B.2) and the family look of the sibling web UIs (§12.0);
  - tally (§10.3);
  - NMOS details for `mxl-nmos` (§3.1);
  - a release plan (§19);
  - the platform contract G1–G14 written out in full (Appendix A), so the spec is self-contained.
Repository: `LeeO86/mxl-audio-mixer` (name can still change)
License: MIT (like the sibling repos; check every dependency's licence against it)
Aligns with: the **media function guideline G1–G14 (v1.0.0 contract, Appendix A)** and the
sibling repos `LeeO86/mxl-decklink`, `mxl-st2110-gateway`, `mxl-fabrics-agent`,
`mxl-multiviewer`, `mxl-webrtc-monitor`, `mxl-test-player`, `mxl-srt-gateway`,
`mxl-color-corrector`, `mxl-replay`

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119.

---

## 1. Purpose and concept

`mxl-audio-mixer` is a broadcast audio engine built for MXL, not a conventional mixer
adapted to it. It combines a freely routable **audio matrix**, **dynamically built
channel strips**, professional **broadcast DSP**, **loudness and speech intelligence**,
**automatic mixing**, a **control room** with PFL/AFL and talkback, a visual **logic
editor**, **VCA/DCA** groups, and **master/slave** operation for remote production.

Core ideas (from the concept paper this spec is based on):

1. **Everything is a matrix.** Any input can contribute to any output at any level.
   Buses and outputs are sources too, so mix-minus, nested buses, monitoring and
   talkback paths are ordinary routing. Feedback loops are allowed only through an
   explicit block delay, so the graph stays causal and deterministic.
2. **Channel strips are processing graphs.** A strip is a configurable chain of
   processing nodes (EQ, compressor, de-esser, …) with insert/aux tap points anywhere.
   Nodes are added, removed and reordered at runtime.
3. **Processing belongs to the signal path,** not to a physical input: the same nodes
   can sit on an input, aux, group, bus, output, monitor path or N-1.
4. **N-1 is a first-class routing abstraction:** select channels → "Create N-1"; the
   result is a normal signal that can be processed and routed further.
5. **DSP, analysis/control and UI are separate layers.** Detectors produce
   information; the control engine turns information into parameter changes; the DSP
   engine applies them at block boundaries. The UI is just one client of the API.
6. **The operator sees a console; the engine sees a graph.** High-level operations
   (group, N-1, stereo pair, VCA) generate the graph underneath.

Out of scope for v1: hardware control surfaces (protocol hooks prepared, §12.4),
plug-in hosting (VST/LV2), immersive/object audio beyond 7.1.4 bus widths, sample
rates other than 48 kHz, recording.

---

## 2. Architecture

```
                 ┌───────────────────────────── UI / API ─────────────────────────────┐
                 │ Console · Control room · Graph/routing · Logic editor · Snapshots  │
                 │ REST + WebSocket · WebRTC (monitoring, talkback) · Remote link     │
                 └──────────────────────────────┬─────────────────────────────────────┘
                                         configuration / commands
                 ┌──────────────────────────────▼─────────────────────────────────────┐
                 │ CONTROL ENGINE (non-real-time threads)                             │
                 │ graph compiler · logic runtime · VAD · loudness · auto-mix ·       │
                 │ auto-level · ducking · automation · smoothing targets · snapshots  │
                 └──────────────────────────────┬─────────────────────────────────────┘
                              compiled plans + parameter messages (lock-free queues)
                 ┌──────────────────────────────▼─────────────────────────────────────┐
                 │ DSP ENGINE (real-time thread(s))                                   │
                 │ MXL readers → plan execution (gain, EQ, dynamics, delay, mix,      │
                 │ matrix, metering taps) → MXL writers, monitor/WebRTC taps          │
                 └──────────────────────────────┬─────────────────────────────────────┘
                                               MXL
                          MXL audio inputs ◄───┴───► MXL audio outputs
```

- **Real-time rule:** the DSP thread never allocates, locks, logs synchronously or does
  I/O other than MXL reads/writes. Communication with other threads uses lock-free
  single-producer/single-consumer queues and atomically swapped plan pointers
  (old plans freed on the control side).
- **Denormals:** the DSP thread sets flush-to-zero and denormals-are-zero (x86 MXCSR
  FTZ/DAZ, or the equivalent) at start; tests still cover denormal inputs.
- **Thread pools follow the container's CPU limit, not the host.** Rust thread pools
  (tokio, rayon, FFT libraries) size themselves to the host's cores by default. In a pod
  with a CPU limit that leads to CFS throttling, which stops *every* thread of the
  container for the rest of a 100 ms period, the DSP thread included. Size every pool
  from the cgroup CPU limit (`/sys/fs/cgroup/cpu.max`), and keep non-real-time work at
  least one core below the limit.
- **Plans:** the control engine compiles the routing/processing graph into an
  **execution plan** (topologically sorted node list, buffer assignments, latency
  compensation delays, matrix coefficients). A new plan replaces the running one at a
  **block boundary**; nodes that exist in both plans keep their DSP state (filter
  memories, envelopes) so unrelated paths are not disturbed.
- **Parameters:** changes are messages `{node, param, value, ramp}` applied at the next
  block; gains and filter coefficients are smoothed (ramp default 10 ms) to avoid clicks.

---

## 3. Technology

- **Rust** (stable, edition 2021 or newer). DSP code in safe Rust with explicit SIMD
  where it pays (`std::simd` when stable on the chosen toolchain, else `wide` or
  target-feature intrinsics), and a scalar reference path used by tests.
- **MXL:** the official MXL Rust bindings from `dmf-mxl/mxl` if available at the pinned
  revision; otherwise thin FFI bindings to the C API, generated with `bindgen`. MXL pin:
  `release/v1.1` at `218ddaa` (platform pin), built with
  `-DMXL_ENABLE_FABRICS_OFI=OFF`.
- **NMOS (IS-04 v1.3, IS-05 v1.2, BCP-007-03):** the shared Rust crate **`mxl-nmos`**
  (§3.1). No NvNmos, no nmos-cpp, no C++ toolchain in this repo.
- **WebRTC:** through the platform's **preview contract** (Appendix B.1). The mixer
  publishes monitor paths as Opus over RTSP to MediaMTX, which serves them by WHEP. It
  reads browser talkback that MediaMTX received by WHIP, over RTSP. Without a shared
  MediaMTX the mixer starts its own as a supervised child process. Opus via `libopus`;
  RTSP with a small Rust client or the MediaMTX API.
  - An in-process WebRTC stack (e.g. the sans-IO `str0m` crate) is allowed only if a
    measurement shows that the MediaMTX path cannot meet the monitoring latency (target
    ≤ 150 ms glass-to-ear in the browser). Record the measurement in
    `IMPLEMENTATION_PLAN.md`.
  - No GStreamer anywhere.
- **Web/API:** `axum` (or equivalent) for REST, WebSocket and static UI; UI in
  **Vue 3** embedded in the binary, no CDN. Node-graph editors (routing view, logic
  editor) with a maintained MIT-licensed Vue flow/graph library (e.g. Vue Flow).
- **Persistence:** show files and snapshots as JSON under `/config` (G1).
- Tests: `cargo test`, property tests (`proptest`) for DSP invariants, integration
  tests with libmxl and an nmos-cpp registry container.

### 3.1 NMOS via the shared crate `mxl-nmos`

- `mxl-nmos` is a pure-Rust NMOS node library, extracted from the NMOS node of the
  Strom fork (`LeeO86/strom`), which already implements IS-04 v1.3, IS-05 v1.2 and
  BCP-007-03, passes the AMWA BCP-007-03-01 suite and meets the platform contract
  (NMOS seed, DNS-SD off by default, announced IP, registration, deregistration on
  shutdown). It lives in its own repository (`LeeO86/mxl-nmos`) and is used by both
  Strom and this mixer.
- The mixer depends on a **tagged release** of `mxl-nmos` (git dependency with tag, or
  a private registry later); never on a branch.
- What the mixer needs from the crate (and therefore what the extraction MUST
  provide): one Node and Device; dynamic creation and removal of MXL audio senders
  (Source + Flow + Sender) and receivers at runtime; receiver activation delivered to
  the application **without restarting anything** (the application applies the new
  `mxl_domain_id`/`mxl_flow_id` to one receiver); IS-04 `subscription` updates;
  BCP-004-01 receiver capabilities; BCP-002-01 group hints; `NMOS_SEED`/UUIDv5 IDs,
  `NMOS_LABEL`, `NMOS_TAGS`; static registry with heartbeats and re-registration;
  readiness = registered and listed by the Query API; deregistration on shutdown;
  persistence hook for active connections (G9).
- Anything the mixer needs that the crate lacks is added **in `mxl-nmos`** (with tests
  and the AMWA suites there), not worked around in the mixer.
- CI of the mixer still runs the AMWA suites IS-04-01, IS-05-01, IS-05-02 and
  BCP-007-03-01 against the mixer itself.
- **NMOS behaviour learned on the platform** (the crate provides it; the mixer relies
  on it):
  - Scheduled IS-05 activations carry **TAI** timestamps. They are compared with
    CLOCK_TAI, not UTC.
  - An activation is accepted (staged → active) without waiting for the flow. A receiver
    whose flow does not exist yet goes to `waiting` and starts reading when the flow
    appears. The platform's fabrics agent mirrors flows to a node *because* a receiver
    there was activated, so the flow often appears after the activation.
  - `master_enable: false` is a normal activation (that receiver goes silent), not a
    reject.
  - BCP-007-03 allows a sender's `mxl_flow_id` to differ from its IS-04 Flow id. Never
    assume they are equal.
  - Readiness depends on registration; liveness never does. A restarting registry must
    not restart the pod.
  - AMWA in CI: receiver caps carry a version (BCP-004-01). With DNS-SD off, the tests
    that need DNS-SD cannot run; list them as expected "not tested" results instead of
    hiding them. Pull the testing-tool image from a mirror or with a Docker Hub login
    (rate limits broke CI runs of the sibling repos).

---

## 4. Signals, inputs, outputs, timing

### 4.1 Format

- 48 kHz, 32-bit float internally (64-bit accumulators for summing busses and
  loudness integration).
- **Block size** configurable: 48, 96, 144, 240 samples (1, 2, 3, 5 ms; default 96).
- Channel formats for strips and buses: mono, stereo, 3.0, 5.1, 7.1, 5.1.4, 7.1.4 (linked
  processing across a strip's channels). The format of a strip or bus can be changed
  in operation: its chain, sends and settings stay; nodes that cannot run on the new
  format are bypassed and flagged; the change fades.

### 4.2 MXL inputs (NMOS receivers)

- `MIXER_INPUT_FLOWS` audio receivers (default 16; each an `audio/float32` MXL flow
  with 1–64 channels). Each receiver has a label and group hint; activation accepted
  before the flow exists (`waiting`), IS-04 `subscription` updated; mirror domains
  resolved via the scan path (G2).
- **What is connected, and an alias (C2, 1.5.0):** each input shows the name of what
  is connected: the IS-04 label of the sender named by the IS-05 activation
  (`sender_id`), read from the Query API, else the `label` of the MXL flow's
  `flow_def.json`. It is looked up off the control path (a background task: on a
  change of sender or flow, again every minute for renames, a miss after 30 s; a Query
  API that does not answer is left alone for a backoff of 5 s growing to 1 min, shared
  by all inputs), never by the DSP or a change. The input's label is the operator's alias, kept with the inputs; strips that
  read only that input and still carry the old alias as name take a new alias.
- **Routing from the UI (C3, 1.5.0):** the graph view lists the audio flows of the
  visible domains and routes an input through its own IS-05 receiver (a PATCH of its
  staged endpoint on the loopback), as a controller would, so registry, saved
  connections and UI agree.
- **Input patch:** channels of input flows are patched to input strips (any channel to
  any strip, with linked groups for stereo/5.1). 1.6.0 (D1): the mix's own outputs
  are inputs too, read in the same block without extra delay: a bus out, a strip's
  direct out at any tap, a virtual output (its source). A patch that closes a loop
  (sends, subgroups, mix-minus, keys, direct outs, virtual outputs, a logic route) is
  refused with the loop named; so is an input routed to an own output flow that
  carries that input (UI route, IS-05 activation and later mix changes). Channels of
  one strip that arrive with different latencies are aligned to the latest. A flow format change (channel count)
  is handled without restart; unpatched channels are ignored, missing ones are silent
  and flagged.
- **Alignment and latency:** each input is read at
  `t_out − (MIXER_READ_OFFSET + input_extra_delay)`; `input_extra_delay` is per input.
  Inputs with the same extra delay are therefore time-aligned on the TAI timeline;
  inputs with different extra delays are read that much apart (1.5.1 note: the
  outputs take their inputs' timestamps, §4.4). Late or missing samples
  are counted and concealed: the last block read is played back and forth (reversed
  from its end, so it joins without a jump) while a 10 ms fade-out runs, and the next
  block cross-fades from it over 1 ms (1.7.3; before, the last sample was held and
  faded out). A long gap ends in silence.
  - **`auto` is the default for `input_extra_delay`.** The mixer measures each input's
    **arrival lag**: how far the flow's head index trails the end of each read block
    (every block, also those without a commit: a writer that commits in batches is
    furthest behind just before its next commit), as a distribution, with the 99.9th
    percentile over a sliding window. A block is late exactly when its lag exceeds the
    read offset plus the extra delay. 1.6.0 (D310): the delay covers the **worst
    lag of the last minutes** (`MIXER_INPUT_DELAY_WINDOW_S`, 5 min) plus a margin
    (`MIXER_INPUT_DELAY_MARGIN_MS` 1 ms + `MIXER_INPUT_DELAY_MARGIN_PCT` 20 % of that lag
    above the read offset), within a configurable maximum, and changes only with a fade
    (or only on operator confirmation, configurable): up at once (also when a single
    block was late), down only when the worst lag of the window stayed lower for a hold
    time (`MIXER_INPUT_DELAY_HOLD_S`; 5 s window and hold in an input's first minute;
    it starts at its flow's last delay), so it does not follow every outlier and a long
    tail does not cost a block per new spike. Local inputs keep about the same delay.
  - Manual stays possible. The lag is exported per input (§15), so the right value can
    be read off.
  - **Measured on the platform:**
    - Local flows arrive within about 1–5 ms.
    - Flows mirrored from another node by the fabrics agent (RDMA, about 210 samples
      per transfer) arrived up to 35 ms late on a test server and needed about 120 ms (6 video
      grains) on a cluster.
    - ST 2110 gateway audio in MXL arrives in packet batches.

    A fixed 2 ms offset only works for local inputs.
  - **Read audio as late as possible:** the block's read happens just before its
    deadline, with a bounded wait for samples that are almost there. It does not happen
    at the start of the block period.
  - **Start-up:** the first windows after an input (re)opens are filled with silence and
    not counted as missing.
- **MXL flow life cycle** (known MXL behaviour at the pinned revision):
  - A flow is **deleted when its last writer releases it** and comes back with a new
    inode when the writer restarts. A reader on the old inode sees nothing. The mixer
    re-opens an input when its flow is re-created (inode or id change) and when the head
    index stops moving for a configurable time.
  - **Audio flows have no `lastWriteTime`.** Stall detection must watch head-index
    progress, not timestamps. A stalled input is counted, logged once per state change
    (`input_stalled` / `input_resumed`) and shown in the UI.
  - `FLOW_INVALID` is returned only with TOO_EARLY. Never treat it as a reason to give
    up an input.

### 4.3 MXL outputs (NMOS senders)

- Any bus, output, N-1, aux, group or monitor path can be published as an MXL audio
  flow (`audio/float32`, channel count = signal width or a configured layout). Each
  published signal is an NMOS sender (Source + Flow + Sender), group hint by signal
  name. Publishing/unpublishing at runtime creates/removes the sender; IDs derive from
  `NMOS_SEED` + stable signal ID, so they survive restarts (G3).
- A bus is published as its bus out: post-fader, or at any tap of the signal
  (`outputs[].tap`, set in the flow view of the processing view, §12.2); its
  reported processing latency is the tap's.
- **Direct outs (C5, 1.6.0)** are blocks of a strip's flow (`direct-out` nodes, §5.1),
  several per strip, each published where it sits. Output keys: the strip's id for
  the direct out `out` (the key a strip's direct out had before 1.6, so its MXL flow
  and NMOS sender ids stay), `<strip>/<node>` for the others. A pre-1.6 direct out
  (`outputs[]` of a strip) becomes the block `out` at the same point when the show
  loads (a `fader` node in front of it for post-fader; an `auto` node before it for
  pre-fader, which was after the auto gain): same sound, same ids. At the `input`
  or `post-pan` tap (outside the chain) it stays in `outputs[]`.
- **Inserts (C4, 1.6.0)** send as a published output too (key `<signal>/<node>`, §5.1).
  The key, `source`, `node` and `kind` of these outputs are in the status, so the
  routing can offer them (D1).
- Outputs are written into the mixer's own domain (G2) on the TAI timeline.
  - **Commit size is separate from the DSP block size:** `MIXER_OUTPUT_COMMIT_SAMPLES`
    (default = one block; per output overridable, e.g. 240 or 480).
    - Tiny commits are fine for local readers. But when the fabrics agent replicates an
      output to another node, every commit becomes a transfer. On RDMA (verbs), many
      small transfers caused receiver-not-ready errors and once only 4 % replication.
    - Test the chosen default with a mirrored output (§17).
- **Stable MXL ids:** the output domain id and every output's MXL flow id derive from
  `NMOS_SEED` + the stable signal id, like the NMOS ids. Downstream readers then keep
  receiving after a mixer restart or upgrade. A format with another channel count than
  the output's first one has its own flow id (1.9.0; the count is added to the name):
  a reader keeps the channel count it opened a flow with. The sender id stays.
- **Virtual outputs (C7, 1.5.0):** `MIXER_OUTPUT_FLOWS` fixed outputs (labels and
  formats and optional stable keys from `MIXER_OUTPUTS`, default stereo), symmetric to
  the receivers: each an MXL flow and an NMOS sender (key `out-vout:<key or slot>`) from
  the start, with ids from `NMOS_SEED` and the key (else the slot), so the production's designer can wire them before the
  operator does anything. The mix says what feeds each (`virtual_outputs`): a strip's
  direct out or a bus at a tap, a control-room monitor (its clean feed: the selected
  source in the monitor's format and down-mix, before solo, listen-back, talkback dim,
  checks, level and bass management; or its speaker feed, exactly what the speakers
  get), or an input straight through
  (no strip). A source of another format goes through the width mapping (down-mix,
  §4.1); the flow's format never changes. Without a source the flow carries silence.
  The published outputs (Publish in the UI) stay for ad-hoc feeds; both are shown the
  same way in the graph and routing views.
- Writers stay open across plan swaps. A published output's writer is closed only when
  the signal is unpublished or the mixer stops. Closing deletes the flow (see the life
  cycle above), and every downstream reader then has to re-open it.

### 4.4 Timing and latency

- The DSP loop is clocked by TAI: block n covers samples `[n·B, (n+1)·B)` of the
  block clock (each output's index is offset from it, below); it starts when the input read deadline for that block is reached.
- **Outputs keep the input timestamps (1.5.1, the owner's decision):** a sample read
  from an input at MXL index i leaves on every output (bus, direct out, monitor,
  published or virtual) at index i plus only the algorithmic latency of its path,
  and that latency is compensated too: block n of an output ends at index
  `(n+1)·B − (MIXER_READ_OFFSET + d + L)`, d the largest extra delay among the inputs
  that reach the output (found from the plan's steps; sends at gain 0 count, keys do
  not), L its path's look-ahead (limiter, leveler; plain pass-through, gain and EQ
  have none). Samples are written at the same time as before (listening latency on
  monitors and in-ears is unchanged); only their index changed. Measured on the
  platform before 1.5.1: an AV-sync signal through an input straight to a virtual
  output was re-stamped by +39 ms (read offset 2 ms + the input's automatic delay
  for a writer that commits a video frame of audio at once).
  - **Write delay:** readers of an output need a read offset of at least
    `MIXER_READ_OFFSET + d + L + commit + one block` (the head index is written one
    commit at a time, after the block's processing): `write_delay_ms` per output in
    the status, metric `output_write_delay_ms{output}`. It changes with d at run
    time, so it is not an NMOS tag.
  - **A change of d or L** moves the output's index: the output fades out with the
    input whose delay changes and in after the jump; indices already written are
    not written again, a gap is written as silence.
- **Latency budget (target):** `MIXER_READ_OFFSET` (default 2 ms) + one block + processing
  ≤ 5 ms end-to-end for default settings **with local inputs**, measured and exported
  (§15). Mirrored inputs add their measured arrival lag (§4.2). The UI shows each input's
  effective delay and the resulting latency per output.
- **TAI check at start:** all MXL timing is TAI. If CLOCK_TAI − CLOCK_REALTIME is not
  the current TAI−UTC offset (37 s since 2017), log an error and show a banner. Start
  anyway, but mark the timing as untrusted in `/readyz` details and the metrics. A host
  whose kernel TAI offset is unset puts every grain 37 s off.
- **Delay compensation:** nodes report their latency (e.g. look-ahead limiter); the
  plan compiler inserts compensating delays so that parallel paths summed into the
  same bus stay phase-coherent. Compensation can be disabled per bus (for minimum
  latency paths like talkback/IFB).
- **Feedback:** a cycle in the graph is only accepted if it contains an explicit
  `block delay` node (≥ 1 block); otherwise the compiler rejects the change with a
  clear error.

---

## 5. Routing model

- **Signals:** inputs, input strips, auxes, groups/subgroups, buses, N-1s, outputs,
  monitor paths, talkback, oscillator. Every signal can feed the matrix.
- **Matrix:** any signal → any summing point at a gain (−∞…+10 dB), with mute and
  phase; pre/post tap selectable per send (tap points: input, pre-EQ, post-EQ,
  pre-dynamics, post-dynamics, pre-fader, post-fader, post-pan, or after any node).
### 5.1 The signal flow (1.6.0, C3–C7)

- A strip is patch → trim and polarity → **its flow** → panner; a bus is the sum of
  its sends → its flow. The flow is the chain (§6): processing nodes and the flow
  blocks, in order:
  - `fader` (C3): the fader stage (fader, audio-follows-video, mute; a bus: fader
    and mute) runs here; nodes after it run post-fader. At most one. Without one the
    fader stage follows the chain (every show before 1.6: the same sound).
  - `auto` (C6): the gain-sharing automixer and ducking (§8); anywhere, also after
    the fader. Without one it acts just before the fader stage; on a strip made since
    1.7.0 (`auto_after_fader: true`, set when a strip is created) just after it (the
    VAD and the automix's level still read before the fader, so the sharing does not
    follow the operator's fader). An older strip keeps it before the fader. The VAD
    reads at the node's input.
  - `direct-out` (C5): published here (§4.3); the signal passes on. Strips only.
    Since 1.7.0 a tap with a path of its own (C4): the processing nodes whose
    `branch` names it run, in chain order, on its signal only (not in the flow, no
    tap after them; deleting it deletes them); with `pre_trim` it reads the strip
    before its trim and polarity (C5). Its layout (C3) is the strip's or narrower,
    down-mixed with its `downmix_set` or the default preset; a wider one is refused
    where it is set (an older show keeps its own and sounds as before), and a strip
    narrowed below it makes it follow the strip.
  - `insert` (C4): the signal leaves as a published MXL flow (the send, at its send
    level, metered) and comes back on a chosen input (the return: from a first
    channel, the signal's channel count, at its return level, metered), which replaces
    it from here on. **No delay compensation** (the owner, 2026-11-05): the return is
    mixed in when it arrives. Bypass ramps to the dry signal; the send keeps going. The
    round trip is measured off the DSP thread: the meter thread, which gets the send
    and return blocks anyway, sums each to mono, decimates by 8, and about once a
    second cross-correlates the last 2048 return samples with the send at every lag
    up to 500 ms; the best normalised correlation, when ≥ 0.5 and the best peak
    more than 4 lags away at least 0.2 lower (a steady tone is not clear), gives the
    lag (parabolic refinement), shown with the output (`round_trip_ms`). A value not
    measured again for 5 s, or of an insert whose return changed, is forgotten. A return without
    an input passes dry.
- **Taps** (C7): `pre-fader` is the fader stage's input, `post-fader` the flow's end
  (after the fader and every node after it; what goes to the panner), `{"after":
  "fader"}` right after the fader, `{"after": <node>}` after any block. A send, key,
  bus out or virtual output takes any of them; the flow view sets them by drag.
  Before 1.6 these were the same points (nothing ran after the fader).
- **Meter:** a strip's meter reads after its fader and before its mute (A3), also
  with nodes after the fader; a bus's reads its output. Since 1.7.0 (C7) a strip
  or bus can have its own `meter_tap`: any of its taps in its own width (not a mono
  strip's post-pan); one whose point is gone (a deleted node) reads at the default
  again (`Control::stage`).
- **Real time:** the blocks are gain steps, patches, meters and output steps of the
  plan like every other; nothing allocates on the DSP thread.
- **Monitors** (§10.1) have no flow blocks: their chain refuses `fader`, `direct-out`
  and `insert`.
- **Rollback to 1.5.1** (the rollback target, unchanged): saved state (`mix.json`, the
  show history, the export) is written so 1.5.1 loads it with the same published
  outputs: every strip's direct out `out` also as its 1.5 output entry (nearest
  1.5.1 point: post-fader after the fader node, pre-fader when only new blocks lie
  before the fader, else after the nearest node 1.5.1 knows), every tap 1.5.1 lacks
  (after a new block, or after the fader) as the nearest one with the exact one in
  `tap_exact` beside it (a virtual output's beside its `source`). 1.6 reads
  `tap_exact` back and drops the entry of `out` when it loads its own file; 1.5.1 drops what it
  does not know (also `tap_exact` and `patch_exact`) and saves `mix.json` at once, so
  back on 1.6 the mix is 1.5.1's form; the 1.6 show stays in `mix.json.newer`, which
  1.6 names in a `load_warnings` note (copy it over `mix.json` to go back to it).
  1.7.0: a chain with nodes on a direct out's path is written without them (1.5.1
  would run them in the flow) and whole in `chain_exact` beside it, which 1.6 and
  1.7 put back; a direct out before the trim is the 1.5 output at the input tap. In 1.5.1 such taps are approximate, units after the fader run before
  it, inserts pass dry, other direct outs and insert sends are gone, the down-mix
  settings fall back to the parametric down-mix. The rollback uses the saved `mix.json` (and
  the history); a 1.6 export file does not import into 1.5.x (its strict import
  refuses the new fields, e.g. `schema`, `surround`).

### 5.2 Routing details

- **Input sets A/B (1.7.0, B5):** a strip of any format can have a second patch,
  `patch_b`, prepared beside its patch (`patch`, A); `input_set` (`a`, the default, or
  `b`) says which one is heard. Design: both sets are in the plan and read every block
  into a buffer each (aligned to the later of the two); two gain nodes sum them into
  the strip's input (the heard set's at 1, the other's at 0) before the trim. A switch
  only moves those two values, so the DSP thread ramps them (a short linear
  crossfade: the change's `ramp_ms`, default 10 ms; logic actions 10 ms) with no plan
  swap and no allocation, and the strip's processing (trim, chain, fader, sends) stays
  as it is. A set's node changes with its sources, so a repatch of the heard set fades
  in as before and a repatch of the other one is silent; adding or removing the B set
  leaves the heard path alone. Both sets count for the signal order and loop checks.
  Without `patch_b` nothing changes (old shows load as before; the fields are left out
  of the JSON while unused). The input dialog, the strip's A/B button, the graph view
  (click a strip) and the logic's `set-input` action switch it; it is not part of
  snapshots (like the patch). A rollback drops both fields (the strip reads A).
- **Per-send surround panning:** a send from a mono or stereo source into a 5.1, 7.1,
  5.1.4 or 7.1.4 bus can have its own surround panner (`pan`: position, spread,
  divergence, LFE, as the surround panner node; the heights of 5.1.4/7.1.4 get none).
  It replaces the strip's stereo panner for that send (a post-pan send then reads the
  strip before its panner); for other sources and buses it is ignored. A send with a
  block delay cannot have one (the API refuses it).
- **The strip's surround panner (1.6.0, A6–A8):** a strip's `surround` pans its
  post-pan sends into every 5.1, 7.1, 5.1.4 or 7.1.4 bus, each in that bus's own
  layout (height only on 5.1.4/7.1.4), read before the strip's L/R panner, as a
  ramped matrix per send; a send with its own `pan` keeps that, other taps and a
  block-delay send are not panned, and every other bus gets the L/R pan. A mono or
  stereo strip has one position (position, height, spread, divergence, LFE, "LFE
  only"); a wider strip one per channel, a channel without one (and every LFE) maps 1:1
  through the width mapping. "LFE only" (`lfe_only`, 1.7.0 B2) silences the main
  speakers and feeds the LFE at the position's LFE level (0 dB while that is off).
  In the UI (1.7.0, B3/B4) the position is placed anywhere inside the circle: the angle
  is the azimuth, the distance from the centre the spread (on the circle 0 %, in the
  centre 100 %); the height of 5.1.4/7.1.4 is a vertical slider beside the pad (no inner
  ring). A wider strip's matrix is one ramped column per channel (a node holds
  at most 24 values), each summed into the bus by the send. The L/R panner itself is a
  mono pan, a stereo balance (and width), or for wider strips a balance: the left
  channels (L, Ls, Lss, Lrs, Ltf, Ltr) and the right ones with the stereo balance law,
  the others unchanged. Until 1.5 the surround panner was a chain node that turned the
  post-pan tap into its layout; a show of 1.5 loads with an active node as the strip's
  position (the layout is dropped; a bypassed node, one on a bus and a logic
  `set-param` on it are removed, the last listed in `load_warnings`).
- **Unfolded strips (1.6.0, A13):** a strip of two or more channels has, per channel,
  a member with offsets `{fader_db, trim_db, mute}` (`members`, left out while empty):
  the channel's fader is the strip's fader plus its offset (VCAs on top, at most
  +15 dB; an offset of −∞ silences it), its trim the strip's trim plus its offset (held
  to ±42 dB), and a member mute silences that channel alone (after the meter, like the
  strip's mute). They are values of the existing per-channel fader, trim and mute gain
  nodes, so moving them never changes the plan. Linked (the default, `unlinked` false)
  the console moves the strip's own value when a member moves, so every offset stays;
  unlinked it moves only that member's offset. The pan is never linked (the surround
  panner has a position per channel); the chain, its order and parameters, the sends,
  the patch and the polarity stay one per strip. A format change resizes the members
  (a mono strip has none) and keeps the surround panner only where it still fits.
  Snapshots keep the members (their fader, trim and mute offsets recalled by the
  fader, trim and mute classes) and the surround panner (pan class).
- **Saved model version (1.6.0):** a mix carries `schema` (16); one without it (1.5
  and older) is upgraded once when it is loaded or imported, and the operator is told
  what sounds different (one `load_warnings` entry per converted strip, starting
  "1.5 show: "; a banner; `upgraded` in the import's answer).
- **Width mapping:** mono→stereo (pan law selectable: −3 dB default, −4.5, −6, 0),
  stereo→mono (sum −3 dB or −6 dB), up/down-mix for 5.1/7.1. Since 1.7.0 every
  down-mix is a named preset (below); until 1.6 it was adjustable as ITU-R BS.775
  levels (centre, surround and LFE levels, normalisation), mix-wide and per target
  bus or monitor.
- **Down-mix presets (C8, 1.6.0; presets only since 1.7.0):** several named
  presets, each a gain matrix for every pair of formats, so they cover the largest
  bus format (7.1.4 and every narrower one). They start from the reference rules,
  the owner's `downmix.json` (`assets/downmix.json`, kept verbatim): for each source
  channel an ordered list of alternatives (target channels with gains); the first
  whose channels the target has all is taken, a channel without one is dropped
  (5.1's Ls / Rs are its Lrs / Rrs, mono is its C; −3 dB is 1/√2); the pairs edited
  in the matrix view are stored. A preset applies wherever a format narrows and the
  target lacks a channel of the source (sends into buses, direct outs, monitors,
  published layouts); mono sources and stereo into mono keep the pan law and the
  mono sum. One preset is the default (`settings.downmix_set`, always set); a bus,
  a monitor or a direct out picks another or none (the default): a choice only, no
  parameters there. A new show starts with "Reference". 1.7.0 converts what older
  shows hold in `Control::stage` (every load and change path), sounding the same:
  the parametric levels of a mix without a preset (a 1.5 show) become a preset made
  the default, a bus's or monitor's own levels one preset per distinct set, a 1.6
  preset with the surround-to-side rules or normalisation gets every matrix stored
  (the options are gone), a name with "downmix.json" becomes "Reference". The
  levels stay in the file for 1.5.1; a parametric `downmix` from the API is
  refused. The stored matrices no longer follow a later change of the
  stereo-to-mono sum (they did as parametric levels into mono).
- **High-level operations** that generate the graph:
  - **Group:** selected strips → new subgroup bus with routing.
  - **N-1:** selected strips → N-1 bus per selected participant (each receives the sum
    of all others) or one N-1 of the selection; result is a normal signal.
  - **Stereo pair / surround link:** link strips (shared processing and fader).
  - **Mix-minus from bus:** for any bus, generate "bus minus X".
- **Graph view:** a visual routing graph (read-write) for advanced users; the console
  view stays the default.

---

## 6. DSP nodes

All nodes: bypass, per-node latency report, metering tap (in/out), linked operation
across multichannel signals, parameter smoothing.

| Category | Nodes |
| --- | --- |
| Basic | gain/trim, fader, pan/balance/width, M/S encode/decode and width (0–200 %), surround panner (since 1.6.0 the strip's, not a chain node, §5: into 5.1/7.1/5.1.4/7.1.4, position, height on 5.1.4/7.1.4, spread, divergence, LFE; wider strips per channel), phase invert, delay (samples, ms, frames), mute, polarity per channel, summing |
| EQ | parametric EQ (up to 8 bands: bell, shelf, notch, high-pass, low-pass), high-pass/low-pass (12–48 dB/oct), **dynamic EQ** (per-band threshold/ratio/attack/release) |
| Dynamics | compressor (feed-forward, soft knee, sidechain with filter), limiter (look-ahead, true-peak option), expander, gate (with hysteresis, hold), **de-esser** (split-band and wide-band modes, frequency 2–12 kHz, threshold, range, listen/sidechain monitor), ducker (keyed by any signal or by VAD), multiband dynamics (3–5 bands, linear-phase crossover option) |
| Loudness | auto-level (speech-aware loudness controller, §8.2), loudness normaliser for outputs, **leveler** for buses and streams (below) |
| Utility | oscillator/tone (sine, pink/white noise, sweep, EBU stereo ident), block delay (feedback), meter tap |
| Flow (1.6.0, §5.1) | fader position, automixer, direct out (several), insert (MXL send and return) |

- Filter design: biquads/state-variable filters with coefficient smoothing; designs
  documented with references; verified against reference responses (§14).
- Compressor/limiter/de-esser: documented detector types (peak/RMS), ballistics,
  and gain-reduction metering exposed to the UI. Multiband and dynamic EQ also
  report the gain reduction of every band.
- Surround panner spread: each speaker's power is (1 − spread) × the point source's
  plus spread × an equal share; since 1.7.0 (B3) the UI shows it as the dot's distance
  from the centre (the dot on the circle: a point source; in the centre: every speaker
  alike), and the height is a slider of its own.
- **Leveler** (inspired by the idea of master_me, an own implementation, no code
  taken from it): the short-term loudness (BS.1770 K-weighting and channel weights,
  100 ms segments, the last 3 s) is measured in the node, gated per segment: a
  segment below `gate_lufs` (a pause) is left out and holds the gain. After a segment
  above the gate, the gain it heads for is `target_lufs` minus the loudness of the
  window's segments above the gate (at least 4), within `max_gain_db` up and
  `max_cut_db` down; the gain moves there at most `speed_db_per_s` (linear ramps per
  block). A non-finite sample restarts the measurement. Switching `limiter` on or off
  rebuilds the node, so its gain starts again at 0 dB. The
  optional safety stage is a 1 ms look-ahead peak limiter at `ceiling_db` (50 ms
  release; 48 samples of latency, delay-compensated like a limiter). The UI shows the leveler's gain and the limiter's
  reduction. Cost per 96-sample block (release build, one core of the lab host):
  stereo 1.3 µs, with the limiter 3.7 µs; 5.1 3.5 µs, with the limiter 7.2 µs.

---

## 7. Metering and measurement

- Per signal: sample peak, **true peak** (ITU-R BS.1770 oversampling), RMS, PPM
  (selectable scales: EBU, Nordic, BBC, DIN), gain reduction per dynamics node (per
  band for multiband and dynamic EQ: `band_reduction_db`), a leveler's gain
  (`leveler_gain_db`). A
  strip's meter reads after its fader and before its mute, so a muted strip still
  shows its level (drawn grey); a bus's reads its output; either can read at a
  `meter_tap` of its own instead (1.7.0, C7, §5.1).
- **Loudness** per configurable signal (outputs, buses, any monitor point):
  momentary, short-term, integrated, Loudness Range, max true peak, per ITU-R BS.1770
  and EBU R 128 (target −23 LUFS, tolerances configurable); start/stop/reset of
  integration from UI, logic or API.
- Spectrum analyser (FFT, 1/3- or 1/6-octave display) on any tap point (computed on the
  control side from tapped blocks, never in the DSP thread).
- Phase correlation and goniometer for stereo signals.
- Meters are sent to the UI over WebSocket at ≈ 25 Hz (configurable), decimated per
  client subscription.

---

## 8. Intelligence (control engine)

### 8.1 Voice activity detection

- Per selected signal, a VAD producing `speech_active`, `speech_probability`,
  `speech_level`, `speech_onset`, `speech_offset`. v1: a lightweight, CPU-cheap
  algorithm (spectral and energy features with hysteresis); the interface allows a
  model-based detector later. Runs on the control side from tapped audio, with a
  documented detection latency.

### 8.2 Speech-aware loudness (auto-level)

- Controller with a loudness target (e.g. −23 LUFS short-term) and a configurable
  **speech offset** (e.g. +2 LU) while speech is active; attack/release and max gain
  range; freeze when no signal. Implemented as a control algorithm that drives a gain
  node, not as hard-coded DSP.
  - also integrate the following function from this repo: https://github.com/andyweiss/Com-IS-Assist

### 8.3 Automatic mixing

- Gain-sharing auto-mixer (Dugan-style): for the selected channels, each channel's
  gain follows its share of the total level, with last-mic-hold, NOM attenuation,
  per-channel weight and bypass. Optional VAD weighting.
- Implemented as a controller producing gains for the matrix/fader nodes, so operator
  fader moves combine with it (auto-mix gain × operator gain).

### 8.4 Ducking and speech priority

- Duck any signal (music, atmos) under speech detected on other signals, with depth,
  attack, hold, release.

---

## 9. VCA / DCA groups

- **VCA (DCA) groups** control member faders without summing audio: effective member
  gain = member fader + sum of all assigned VCA offsets (dB), nested VCAs allowed
  (cycles rejected).
- VCA mute = mutes members (without changing their mute buttons' own state); VCA
  solo/PFL = PFL of all members.
- **Spill:** selecting a VCA shows its members on the console.
- **Mute groups** (separate from VCAs), with safe/isolate per channel.
- VCAs are controllable from logic, snapshots and the remote link like any fader.

---

## 10. Control room

The control room is a dedicated part of the engine and UI, not just another bus.

### 10.1 Monitoring

- **Monitor sources:** selectable per monitor path from programme bus, any bus/aux/N-1/
  output, any input, external MXL inputs ("off-air", "return"), oscillator. Source
  selection via buttons (configurable source list) and from logic.
- **Solo system:** PFL, AFL (stereo, post-pan), and optional SIP (solo-in-place,
  destructive; requires explicit enable and a solo-safe list). Modes: additive or
  interlock; PFL level trim; automatic PFL dim of the main monitor. PFL on any signal,
  including buses, N-1s, VCAs (members) and outputs.
- **Speaker sets:** main, alt, near-field (each an output signal with its own trim,
  delay, EQ for room alignment and bass management option), plus headphones.
- Monitor controls: level, dim (configurable depth), cut, mono check, phase check
  (L−R), L/R swap, solo L / solo R, reference level preset (e.g. 79/82/85 dB SPL cal),
  talkback dim.
- **Monitor transport:**
  - **MXL:** each speaker set/headphone path is published as an MXL audio flow (NMOS
    sender), so it can be routed via mxl-decklink or the ST 2110 gateway to physical
    speakers.
  - **WebRTC:** any monitor path can be listened to in the browser (WHEP, Opus,
    stereo, low-latency settings), through the preview contract (Appendix B.1): stream
    `<PREVIEW_PATH_PREFIX>/<monitor id>`. **Personal monitoring:** each logged-in UI
    client can have its own PFL and headphone selection without affecting the control
    room speakers (per-client monitor path, limited by `MIXER_MAX_WEB_MONITORS`).
    - Only paths someone listens to are encoded. MediaMTX's API (`MEDIAMTX_API_URL`)
      shows the readers, and an unread path stops encoding after a grace time.

### 10.2 Talkback and communication

- **Talkback:** talkback microphone from an MXL input or from the **browser microphone
  via WebRTC (WHIP)**; talkback buttons route it to selectable destinations (studio,
  IFB/N-1 feeds, remote, auxes) with dim of the control room; latching or momentary.
  - Browser talkback goes WHIP → MediaMTX (`<PREVIEW_PATH_PREFIX>/talkback-<client>`).
    The mixer reads it there over RTSP and decodes the Opus into a talkback signal with
    its own measured delay.
  - Browsers allow microphone access only on HTTPS origins. The platform serves the UI
    over HTTPS; for local tests, use `localhost`.
- **IFB/N-1 interrupt:** talkback can interrupt or mix into N-1 feeds, with per-feed
  priority.
- **Oscillator** to any destination for line-up (tone presets, EBU ident).
- **Listen-back** of any returning feed (e.g. remote return) on the monitor.

### 10.3 Tally and audio-follows-video

- The platform runs a tally calculator that sends **TSL UMD 5.0**. Each target gets
  its own source indexes; the calculator follows the signal path through the vision
  mixers. Details:
  - UDP (default port 8910) or TCP (8911) with DLE/STX framing;
  - SCREEN = target screen; INDEX = source index;
  - left lamp (LH) = red = on air; right lamp (RH) = green = on preview;
  - labels in UTF-16;
  - a full state after every change and at least once per second.
- The mixer has a TSL 5.0 receiver (`TSL_ENABLE`, `TSL_UDP_PORT`, `TSL_TCP_PORT`,
  `TSL_SCREEN`, `TSL_MAP`, as in mxl-multiviewer and mxl-webrtc-monitor):
  - tally is available to the logic editor (§11);
  - **audio-follows-video (AFV)** is a per-strip option: the strip opens (fade, depth and
    times configurable) when its mapped tally index is on air (LH), and closes
    otherwise.
- A vision mixer may do AFV for its own programme audio. The mixer's AFV is for
  productions where the audio console owns the programme mix.

---

## 11. Logic editor ("if this then that")

### 11.1 Model

- A **logic graph** of blocks (rectangles) with typed ports, connected by cables drawn
  in the UI. Signal types: boolean, number, level (dB), event (trigger), string.
- Blocks:
  - **Inputs/triggers:** UI button (soft key), fader position (with the position from
    which it is "high" where it feeds an on/off input), mute/PFL state, meter
    level (with threshold and hysteresis), loudness value, VAD outputs, tally (TSL 5.0
    input), timer/clock (TAI-based), schedule (time of day), NMOS connection state,
    remote-link state, webhook/HTTP endpoint.
  - **Logic:** AND, OR, NOT, XOR, latch/flip-flop, toggle, edge detect, delay,
    debounce, timer/pulse, compare, math (add, scale, map/curve, min/max), select/mux,
    counter.
  - **Actions:** mute/unmute, set fader/VCA (with ramp), set any node parameter, PFL,
    talkback on/off, recall snapshot, start/reset loudness measurement, change monitor
    source, publish/unpublish signal, route an input straight to a virtual output
    (while on; cleared when off), a strip's input set A/B (B while on; 1.7.0, B5), TSL
    tally out, HTTP webhook out, log/marker.
- Each graph can be enabled/disabled, has a name and description, and is saved in the
  show file.

### 11.2 Execution

- Runs in the control engine at a fixed tick (default 100 Hz) on a snapshot of current
  state; actions become parameter messages to the DSP engine. Deterministic evaluation
  order (topological); combinational loops are rejected unless they contain a
  latch/delay block.
- Every block shows its live value in the editor (debug view); a dry-run mode logs
  actions without executing them.

### 11.3 UI

- Canvas with drag-and-drop blocks from a palette, cables by dragging between ports,
  zoom/pan, grouping into sub-graphs (macros) with exposed ports, copy/paste,
  copy of a whole graph into a new or an existing graph, undo/redo, validation
  markers on invalid wiring. Every block, actions too, lands where it is dropped;
  a target not chosen yet (also a webhook's URL) is chosen in the list.

---

## 12. User interface

### 12.0 Family look (UI harmonisation)

The mixer's web UI looks and behaves like the other LeeO86 media functions. Reference
implementations, all public; copy their CSS base and components instead of designing
new ones:
- `mxl-color-corrector` 1.1.x and `mxl-webrtc-monitor` 1.3.x (`web/src`);
- `mxl-replay` 1.4.x, `mxl-multiviewer` 1.4.x, `mxl-srt-gateway` 1.4.x,
  `mxl-test-player` 1.2.x.

- **Header:** node label, the function name and version, and state **pills**: running /
  degraded, NMOS registration, live updates connected, timing trusted (§4.4), DSP load.
- **Banners** at the top for: API unreachable, live updates (WebSocket) lost, a failed
  action (with the server's error text), timing untrusted.
- **Tabs with their own address** (`#console`, `#control-room`, `#routing`, `#logic`,
  `#snapshots`, `#loudness`, `#nmos`, `#status`, `#settings`), so links and reloads
  land on the same view.
- **Light and dark theme** (follows the system, switchable, remembered), with the
  shared colour tokens.
- **Status tab:** the probes (`/livez`, `/readyz` with details), the main `/metrics`
  counters, input arrival lag and state, MXL and NMOS state.
- **Settings tab:** every setting with its value and origin (`environment`, `file`,
  `default`) from `GET /api/v1/config`, plus export and import (G10).
- **Destructive actions** (reset, delete, unpublish, snapshot overwrite) need a second
  press within 3 s; **per-control reset** where a control has a default.
- **Touch first:** every control works with mouse, keyboard and touch (pointer
  events); faders and knobs have fine steps with − and + buttons that repeat while held
  (as the RGB pots of mxl-color-corrector 1.1.0).
- The UI is embedded in the binary (no CDN). Asset paths are absolute (`/assets/…`) so
  that pages under `/widget/` load them.

### 12.1 Console (default view)

- Channel strips with: input select/patch, trim, phase, processing chain overview
  (miniature EQ curve, gain-reduction meters per dynamics node), aux sends, pan, fader,
  mute, PFL/AFL, VCA assignment, meter, name/colour. Strip layers/banks; custom
  views (layouts: user-defined order and banks); group/bus/VCA/master sections.
- Touch-friendly, works on tablets; multiple simultaneous clients stay in sync.
- 1.5.0 (A1–A10): the browser tab's title names the tab ("Console – <label> – MXL
  Audio Mixer"). The name has the strip's width; format, gear and menu share the row
  below. A click on the fader value types a level. Sends show as values (changed in
  Routing). Strips of 8 or more channels are wider; meters above 3 channels have
  narrower bars with channel labels below (not in a strip, where the meter only tells
  whether there is signal). (1.5.0's surround picture in the strip was replaced in
  1.6.0, below.)
- 1.6.0 (B1–B11): strips are selected by a click (Shift: a range, Ctrl/⌘: one more;
  per browser). Several selected are linked: every parameter change on one moves the
  others relatively (offsets kept), on/off values (processor on/off, mute, solo, PFL)
  are set the same on all, pan and the label are never linked; menu and processing
  view actions run on all selected. The linked change is one API call
  (`PATCH /api/v1/signals`, one mix revision). Strips and buses are reordered by
  drag (the show's order, shared by every operator). Views: "All strips", only the
  input strips, only the buses, and the show's custom views (banks of strips, VCAs
  and buses placed freely). The view and bank choice sit next to the tabs. The strip
  and bus menus open as dialogs over the mixer and hold the meter scale, + Strip /
  + Bus, the auto-mix assignment, MIDI learn, Auto, Operations and a copy of all
  settings and the processing (not the label) to another strip or the selected
  ones; an empty console shows one empty strip and bus with their menu.
- 1.6.0 (A1–A13): the strip shows its first channel's source; a click opens every
  channel's source side by side with the Link switch. The name is at the very bottom
  (two lines, then … with the full name as tooltip). The format dialog has "Change to
  …" beside Close, in its style. The pan right above PFL/AFL is L/R only, whatever the
  format; a strip with post-pan sends into a surround bus has a surround button that
  opens the surround panner (§5) in a dialog, a panner per channel for wider strips and
  "Restore 1:1"; the processing view no longer offers the panner as a block. A strip in
  an auto-mix carries the auto-mix's colour mark (a fixed colour by its place in the
  list), and a click on its auto-mix meter takes it out of the sharing (the member's
  `bypass`, shown grey) and back. A strip under VCAs shows a grey "VCA" cap on its
  fader at its position with them. "Sel" beside Mute selects the strip. A strip of two
  or more channels unfolds (the triangle left of its format) into a fader, trim, mute
  and meter per channel under a link bar (§5).
- 1.7.0 (A1–A16): the strip and bus menus open next to their ⋮ button (to its left,
  to its right where there is no room; always inside the window), not as dialogs;
  "Processing" is not in them (the gear opens it). Every strip, bus and VCA has the
  same rows, so the faders and the Mute / Sel / PFL / AFL buttons line up: a strip
  shows either its L/R pan or, when it has post-pan sends into a surround bus, the
  surround button (its L/R pan is then in the surround dialog); a stereo strip's width
  sits under the trim; the auto gain and the VCA names share one row. No auto-mix mark
  beside the gear. The grip to move a strip is a field of dots. "Send to BUS" (and on
  a bus "Receive from") is a dialog with a tick per bus (per source) that is ticked
  when routed: OK adds the ticked (0 dB from the source's output) and removes the
  unticked sends. "Auto-mix" offers "Add auto-mix" (a new one with the strip at once)
  and "Show overview" (the auto-mixes dialog). "Assign VCA" and "Assign mute group"
  tick the strip (or the selected ones) into VCAs and mute groups or make a new one
  with them; "Edit…" there opens the VCA and mute group settings (names, colours,
  recall-safe, remove). A VCA has a ⋮ menu: "Assign channels" ticks its members.
  The toolbar buttons "VCAs & groups" and "MIDI" are gone: the MIDI devices are in
  the menus ("MIDI devices…"), with MIDI learn. "n selected" with Clear sits left of
  the view, on the accent colour. "Copy settings" ticks several targets (OK), or
  copies "To selected" (the source may be outside the selection). An MXL input shows
  what is routed to it, as the graph names it ("RX1 Audio1·2", not "1·2").
- 1.7.0 (B1–B5): a linked input patch goes on into the next inputs (6·1, 6·2, 7·1, 7·2,
  8·1 …). The input dialog edits both input sets (A, B) and which one is heard; a strip
  with a B set shows an A/B button beside its input. The surround panner's dot is placed
  freely inside the circle (the spread), the height is a vertical slider beside the pad,
  and "LFE only" sends a position to the LFE alone.

### 12.2 Processing chain editor

- 1.6.0 (C1, C2): the header has the signal select with ◀ ▶, under it "n of m"
  (its place among the strips and buses), the node count and the latency; "Format"
  stands left of its dropdown. Colours are 16 fixed, muted ones (an older show's own
  colour stays until changed). The fader is a tile of the flow (dashed while it
  follows the chain); a palette unit clicked in goes before it, the drop zone at the
  end is after it. An automixed signal without an automixer node shows a dashed
  automixer before the fader. The insert shows its meters out and in, levels, the
  return input and its MXL flow, and the measured round trip.
- Select any signal → its chain is shown; drag processing nodes from a palette into
  the chain ("I want an EQ here"), reorder by drag, bypass, detail editors for each
  node (EQ curve with handles, compressor transfer curve, de-esser with listen).
- Copy and paste of units: a unit's copy button puts it on the clipboard (this
  browser); on any chain the clipboard bar pastes all of it or one unit (appended), and
  a unit's paste button takes the last copied unit of its type (its parameters; id and
  place stay).
- Flow view below the chain: the signal flow (input, trim, nodes, fader, pan, out) with
  its endpoints where they are taken: sends (bus outs), the published output (direct
  out of a strip, bus out of a bus), keys other nodes take from it (sidechain out), and
  on a keyed node where its key comes from (sidechain in). Dragging a node moves it;
  dragging an endpoint sets its tap. They are the mix's sends, `outputs[].tap` and
  chain keys, so the graph view shows the same.
- 1.7.0 (C1–C7): everything taken from the flow is a tap: an arrow down from the
  gap where it is taken to a row of its own (direct outs, sends, the published
  output, keys, the meter). A direct out's row is its path: units dropped there, or
  added with its "+", run only for it; dragged back into the flow they leave it. A
  direct out dragged into the gap before the trim reads the patched input, into the
  last gap it sits after the fader. Blocks move past the fader (a fader node is
  made when the fader follows the chain); the dashed fader and automixer are
  dragged into place. A move is one change of the chain. The meter tap sets where
  the console's meter reads (↺: the default). The automixer block assigns its strip
  to an auto-mix and shows its gain reduction; a direct out's block offers the
  strip's layout and the narrower ones, with a down-mix preset where one applies,
  and "Before the trim".

### 12.3 Other views

Control room (§10), routing matrix (grid of sources × destinations; a send from a mono
or stereo source into a 5.1 or bigger bus shows a surround panner for that send, §5;
the virtual outputs' sources), graph view (§5; 1.5.0: a send's pan and down-mix,
virtual outputs fed by a wire, an input's alias and flow, double-click to a strip's
processing or the control room, the view kept over a tab switch),
logic editor (§11), snapshots, loudness and metering bridge, NMOS (receivers, senders,
input patch), remote link (§13), settings (G1, G10).

### 12.4 External control (prepared)

- The REST/WebSocket API covers every operator action, so other UIs or automation can
  drive the mixer. Hardware surfaces (e.g. MIDI/HUI, Ember+, OSC) are not implemented
  in v1, but the parameter addressing scheme (stable IDs for every parameter) MUST make
  such mappings possible later; document it.
- MIDI (1.5.0, A7) runs in the browser (Web MIDI; a secure page: https or localhost)
  through the same API calls as the console: Mackie Control (banks of 8 strips, motor
  faders, mute, solo, select, V-pot pan, bank/channel, master, the display; an
  extender for the next 8) and generic MIDI learn (a CC, note or pitch bend on a
  fader, mute, PFL, AFL or pan), with feedback to the device. Mappings are kept per
  browser and exported/imported as JSON.

#### 12.4.1 Desk-bridge API (1.7.0)

A control desk (e.g. a Fairlight desk bridge) drives the mixer through the same REST API and
`/api/v1/events` WebSocket as the web UI. 1.7.0 adds what such a bridge needs. Old shows load
unchanged and old clients keep working: every new field has a default that is not written.

- **Bus type (D1).** `type` on every bus: `main` (default), `subgroup`, `aux`, `matrix`,
  `minus`. A label for the operator and the desk: routing is the same for all types (any bus
  feeds any other; the loop rule stays). A `subgroup` is a label too (D326): its sends are
  taken as stored, no longer locked post-fader at 0 dB (`"subgroup": true|false` is still taken
  and sets the type). 1.6 stored the locked values, so an older show sounds the same. A mix-minus
  follows its `minus` (which does not depend on the type). A 1.6
  show's subgroup and mix-minus buses get `subgroup` and `minus` at load. Every bus in `GET
  /api/v1/buses`, the mix and its events carries `type`.

  ```
  PATCH /api/v1/buses/aux1   {"type": "aux"}
  POST  /api/v1/buses        {"id": "mtx", "name": "Matrix", "format": "stereo", "type": "matrix"}
  PATCH /api/v1/buses/mtx    {"type": "sum"}          → 400 (unknown type)
  ```
- **EQ band on/off (D2).** `enabled` on each band of an `eq` and a `dynamic-eq` node (default
  `true`, written only when `false`). An off band passes the signal as it is and keeps its values;
  switching fades the band over the parameter ramp (no click).

  ```
  PATCH /api/v1/strips/vox/chain/eq-1
  {"bands": [{"type": "bell", "freq_hz": 1000, "q": 1, "gain_db": 6, "enabled": false},
             {"type": "high-pass", "freq_hz": 80, "q": 0.7, "slope_db_per_oct": 24}]}
  ```
  (`bands` is a list: a merge patch replaces it as a whole.)
- **Shared selection (D4).** One selected strip or bus per mix, or none; not saved (empty after a
  restart). A deleted signal leaves it. The desk's SEL and the web UI's selection are the same
  while the web UI's "Web UI follows hardware" is on (default; per browser). Several faders linked
  by SEL go through `PATCH /api/v1/signals` as before.

  ```
  GET /api/v1/selection                  → {"signal": null}
  PUT /api/v1/selection {"signal": "vox"} → {"signal": "vox"}   (404 for an unknown id)
  PUT /api/v1/selection {"signal": null}  → {"signal": null}
  event: {"type": "selection", "signal": "vox"}   (on connect and at every change)
  ```
- **Empty bank places (D5).** In `layouts[].pages[].signals` a `null` is an empty place (a text
  starting with ":", e.g. `":blank"`, is read as `null`). The console leaves a gap there; deleting
  a signal turns its places into `null`, so the faders after it do not move. Saved for older
  versions, a bank is written without its empty places and exactly in `signals_exact` beside it.

  ```
  PUT /api/v1/layouts
  [{"name": "Desk", "pages": [{"name": "Bank 1", "signals": ["vox", null, ":blank", "gtr", "main"]}]}]
  → stored as ["vox", null, null, "gtr", "main"]
  ```
- **Mic preamp (D6).** `preamp` on every strip: `{"gain_db": 0 … 70 (whole dB, default 0),
  "phantom": false}`, written only when not the default. **Stored only:** the mixer does not apply
  it to the audio and sends it nowhere; it is kept for the desk and the operators and later mapped
  to stageboxes (OSC / IS-12). `trim_db` stays the strip's own gain. A PATCH merges; snapshots
  recall it with the trim class; it is in the mix events.

  ```
  PATCH /api/v1/strips/vox {"preamp": {"gain_db": 42}}
  PATCH /api/v1/strips/vox {"preamp": {"phantom": true}}   → {"gain_db": 42, "phantom": true}
  PATCH /api/v1/strips/vox {"preamp": {"gain_db": 80}}     → 400
  ```
- **Live UI (D3).** A change from the desk or the API shows in every browser within one event
  (≤ 40 ms server side plus drawing; measured by `web/tests/live17.mjs`, p95 below 250 ms on a
  console-sized show): pushed mixes are patched into the shown one, so only what changed is drawn.

### 12.5 Snapshots and show files

- **Show file** = complete configuration (graph, strips, routing, logic, layouts,
  control room). **Snapshots** = parameter states within a show, with recall filters
  (per channel/section/parameter class) and safes, crossfade time for faders.
- Auto-save, versioned history, export/import (G10).
- Saved state of a newer version (a rollback) loads without what this version does
  not know: unknown fields and entries of unknown types are dropped and reported
  (`load_warnings` in the status, a UI banner), the original file is kept
  (`mix.json.newer`). The API stays strict (D279).

### 12.6 Widgets for operator screens

The platform's production designer builds operator screens from widgets of several
functions. The mixer offers widgets by the contract in Appendix B.2. Proposed set (the
ids are part of the contract once released):

| id | Params | Shows and controls | min_size |
| --- | --- | --- | --- |
| `strip` | `{strip}` | one channel strip: fader, mute, PFL, meter, gain reduction, name | 120×480 |
| `fader-bank` | `{bank}` or `{strips}` (list) | a bank of strips, as on the console | 480×480 |
| `loudness` | `{signal}` | momentary / short-term / integrated LUFS, LRA, true peak, start/reset | 320×200 |
| `monitor` | `{monitor}` | control-room source select, level, dim, cut, mono | 360×200 |
| `talkback` | `{destinations?}` | talkback buttons (momentary/latching), with browser mic | 260×110 |
| `vca` | `{vca}` | one VCA fader with mute and spill | 120×480 |

---

## 13. Master/slave and remote production

### 13.1 Use case

A **far-side mixer** runs at the remote venue (its own mixer instance on that site's
platform, local DSP, local inputs, local N-1/IFB). The **home mixer** controls it, so
the operator mixes the remote side from the home control room while the audio is
processed where it originates (low latency for local returns, only the result is sent
home, e.g. via the SRT gateway).

### 13.2 Model

- An instance can be **master**, **slave**, or both (master of some, slave to one).
- A master links to one or more slaves over a **remote control link**:
  - control: parameter changes, snapshot recall, logic actions, routing changes,
    with sequence numbers and acknowledgements;
  - state: the slave reports its full state on connect and deltas afterwards;
  - meters: decimated meters (e.g. 10–25 Hz) and loudness values back to the master;
  - audio: **not** carried by the link (media goes via MXL/SRT); optional low-bitrate
    WebRTC listen path for PFL of slave signals.
- **Scope:** the whole slave mixer, or selected strips/sections mapped into the
  master's console as a **remote layer** (marked visually).
- **Transport:** WebSocket over TLS (WAN-capable), authenticated with a pre-shared token
  or mutual TLS (configurable; secrets are never exported, G1/G10). Designed for WAN
  latency and loss: no blocking on acks, last-writer-wins per parameter with sequence
  numbers.
- **Failure behaviour:** on link loss the slave **holds its last state** (fail-safe),
  shows "master lost" and allows **local takeover** by a local operator (configurable:
  allowed/denied/requires PIN). On reconnect, the master sees the diff and chooses
  "push master state" or "adopt slave state".
- **Arbitration:** per strip/section ownership (master or local); conflicting changes
  are rejected with a visible reason.
- Link health in UI and metrics: RTT, lost updates, last-sync time.

### 13.3 v1 scope

One master ↔ up to 4 slaves, full parameter control, state sync, meters, takeover and
re-sync. Redundant "tracking" (two instances processing the same inputs in lock-step)
is a later candidate.

v1's link (README "Remote production"; IMPLEMENTATION_PLAN X5–X10):

- the master connects with `wss://`, and a TLS-terminating proxy sits in front of
  the slave's web port; `ws://` (token in clear) is for a trusted network only;
- one master per slave at a time;
- each side pings every second and drops a peer it has not heard for 5 s; the
  master then reconnects;
- commands are numbered and acknowledged per connection, at most once (not resent);
- a message type a peer does not know is ignored, so versions interoperate.

---

## 14. Platform contract (G1–G14)

The mixer MUST meet the media function guideline G1–G14 like the sibling repos and
document the status per item in its v1.0.0 release notes. The full text is in
**Appendix A**, and the later platform conventions (preview contract, widgets, image
labels, real-time) in **Appendix B**. These appendices are the contract. In particular:

- G1 configuration (env > file > `/config` > defaults; invalid → exit 78; no secrets
  in exported files; remote-link secrets via env/Secret only);
- G2 MXL domains (scan path `/Volumes/mxl`, which must exist; own output domain
  directly below it, created once; an existing different id is kept with a warning,
  never overwritten; `MXL_HISTORY_DURATION_NS`);
- G3 NMOS identity (`NMOS_SEED` UUIDv5 for all resources, `NMOS_LABEL`, `NMOS_TAGS`,
  group hints);
- G4 static registry, `NMOS_DNS_SD=false` by default; G5 `NMOS_HOST_ADDRESS` (pod IP);
- G6 ports by env: `WEB_PORT` default **8190**, `NMOS_PORT` default **3342** (+1 for
  the events WebSocket if used). The built-in MediaMTX (only when `PREVIEW_PUBLISH_URL`
  is unset, Appendix B.1) uses its own port block:
  - `MEDIAMTX_RTSP_PORT` 8954 (127.0.0.1);
  - `MEDIAMTX_WHEP_PORT` 8599 (WHEP and WHIP);
  - `MEDIAMTX_ICE_UDP_PORT` 8199;
  - API off.

  These ports are free on the platform today. Bind failure → 75;
- G7 `/livez`, `/readyz`, `/metrics` (prefix `mxl_audio_mixer_`);
- G8 SIGTERM: fade outputs, release MXL, deregister, optional own-domain cleanup,
  exit 143 within `SHUTDOWN_TIMEOUT_S`;
- G9 IS-05/BCP-007-03 incl. persistence of active connections across restarts;
- G10 `GET /api/v1/config/export`, `POST /api/v1/config/import` (show file);
- G11 image as uid 1000, tags `X.Y.Z`, `git-<sha7>`, `nightly-dev`, label
  `io.dmf.mxl.revision`; G12 Kubernetes example on the pod network; G13 docs; G14 tests.

### 14.1 Further settings

Besides the settings named in the sections above, the mixer has these (the
README's Settings table is the complete list, with every default):

| Setting | Default | Meaning |
| --- | --- | --- |
| `HOST_ID` | the host name | Instance name; the default node label and the start of the default `NMOS_SEED`. |
| `MIXER_CONFIG_FILE` | unset | JSON file with any of the settings (the environment wins, G1). |
| `MIXER_STATE_DIR` | `/config` | Everything the mixer writes itself (show file, connections, history); must be writable, else exit 78. Second name: `STATE_DIR`; both set and different: exit 78. |
| `MIXER_LOG_LEVEL` | `info` | `error`, `warn`, `info`, `debug`, `trace`. |
| `MIXER_BLOCK_SAMPLES` | 96 | DSP block size at 48 kHz: 48, 96, 144 or 240 (§4.4). |
| `MIXER_INPUT_STALL_S` | 2 | An input whose head index does not move this long is stalled and re-opened (§4.2). |
| `MIXER_INPUT_DELAY_MAX_MS` | 150 | Upper limit of an input's automatic extra delay (§4.2). |
| `MIXER_INPUT_DELAY_HOLD_S` | 30 | An automatic delay goes down only after the need stayed at least 1 ms lower this long, at most once per this time; up at once (§4.2). |
| `MIXER_INPUT_DELAY_WINDOW_S` | 300 | The automatic delay covers the worst arrival lag of this window plus the margin (§4.2, 1.6.0). |
| `MIXER_INPUT_DELAY_MARGIN_MS` | 1 | Fixed part of that margin. |
| `MIXER_INPUT_DELAY_MARGIN_PCT` | 20 | Share of the worst lag above the read offset added to the margin. |
| `MIXER_NUMA_LOCAL` | true | A local memory policy at start: no automatic NUMA balancing faults or page moves under the DSP thread (§4.4, 1.6.0). |
| `MIXER_INPUT_DELAY_CONFIRM` | false | An automatic delay change waits for the operator instead of applying with a fade. |
| `MEDIAMTX_BIN` | `mediamtx` | The built-in MediaMTX executable (Appendix B.1). |
| `MIXER_LINK_ROLE` | `off` | Remote link (§13): `off`, `master` or `slave`. |
| `MIXER_LINK_TOKEN` | unset | The link's pre-shared token, 8–200 bytes; a secret (G1), never shown or exported. |
| `MIXER_LINK_PEERS` | unset | Master: 1–4 `ws://` or `wss://` slave URLs, each once, no user or password (else exit 78). |
| `MIXER_LINK_TAKEOVER` | `allow` | Slave: `allow` or `deny` local changes while its master is gone. |
| `TSL_OUT_TARGET` | unset | `host:port` of the logic editor's TSL UMD 5.0 output over UDP (§11.1 "TSL tally out"); invalid: exit 78. |
| `TSL_OUT_SCREEN` | 0 | Its TSL screen, 0–65534. |
| `MIXER_OUTPUT_FLOWS` | length of `MIXER_OUTPUTS`, else 0 | Number of virtual outputs, 0–64 (§4.3). |
| `MIXER_OUTPUTS` | `[]` | Per virtual output `{"key", "label", "format"}`, all optional (the slot number, "Output <n>", stereo). |

---

## 15. Metrics (prefix `mxl_audio_mixer_`)

`dsp_block_seconds` (histogram), `dsp_deadline_misses_total` (blocks skipped as
silence because the DSP thread was more than 20 ms behind, each once; 1.5 also counted the late wake before them), `dsp_longest_stall_seconds` (the longest stall of two blocks or more in the last 60 s), `dsp_wake_late_seconds`
(histogram, 1.6.0), `dsp_thread_page_faults_total{kind}`,
`dsp_thread_context_switches_total{kind}` (1.6.0), `dsp_load_ratio`
(block time / block period), `plan_swaps_total`, `plan_compile_seconds`,
`input_late_samples_total{input}`, `input_lag_ms{input}`, `output_blocks_total`,
`signals`, `nodes{type}`, `loudness_lufs{signal,window}`, `true_peak_dbtp{signal}`,
`vad_active{signal}`, `remote_link_up{peer}`,
`remote_link_rtt_ms{peer}`, `logic_ticks_total`, `logic_actions_total{graph}`,
`dsp_realtime` (0/1: the DSP thread runs `SCHED_FIFO`), process CPU/memory.
The browsers' WebRTC sessions are counted by MediaMTX, not the mixer:
`preview_readers{path}` (below) is their number per stream, read from a shared
MediaMTX's API (the built-in one runs with its API off).

Also:
- `input_arrival_lag_ms{input}` (histogram or p50/p99/p999 gauges);
- `input_effective_delay_ms{input}`; `input_worst_lag_ms{input}`,
  `input_delay_changes_total{input}`, `input_late_events_total{input}` (1.6.0);
- `input_state{input}` (0 unrouted, 1 waiting, 2 running, 3 stalled);
- `input_reopens_total{input}`, `input_missing_samples_total{input}`,
  `input_overrun_samples_total{input}` (the ring had already overwritten the
  samples; `input_late_samples_total` is the source that had not written them);
- `sender_enabled{sender}` (1.9.0: 0 while NMOS has switched the output off);
- `output_commit_lag_ms{output}` (1.5.1: includes the output's offset from the block
  clock, §4.4);
- `output_write_delay_ms{output}` (the read offset an output's readers need, §4.4);
- `virtual_output_routed{slot,output,label}` (1 with a source, 0 silent; §4.3);
- `timing_trusted` (0/1, §4.4), `nmos_registered` (0/1, G7), `build_info{version,mxl_revision}`;
- `preview_state{path}` and `preview_readers{path}` (Appendix B.1);
- `tally_packets_total`.

Grafana dashboard in `deploy/grafana/`.

---

## 16. Performance targets (measure and record)

- Precision 3930 class CPU, one DSP thread: 64 mono input strips each with HPF,
  4-band EQ, compressor, de-esser on 16 of them; 32 buses; 16 auxes; 8 N-1s; 4 VCAs;
  metering on all signals; block 96 samples: `dsp_load_ratio` < 0.5, zero deadline
  misses over 1 h.
- Optional second DSP thread for independent subgraphs (planner partitions the graph)
  if a single thread is not enough; document the result.
- End-to-end latency (MXL input sample → MXL output sample) at default settings
  ≤ 5 ms, measured with a click test.

---

## 17. Testing

- **DSP unit tests:** frequency responses of EQ/filters against reference designs
  (tolerance documented), compressor/limiter/de-esser static curves and time
  constants, true-peak and loudness against the **EBU Tech 3341 and 3342** test
  signals (must pass), pan laws, summing accuracy, denormal handling.
- **Engine tests:** plan swap at block boundary without discontinuities (sample
  continuity check), state preserved for unchanged nodes, delay compensation keeps
  parallel paths phase-coherent (null test), feedback without delay rejected.
- **Logic tests:** evaluation order, loop rejection, latch/timer behaviour, actions.
- **Remote link tests:** two instances, link loss → hold → takeover → reconnect →
  re-sync both directions.
- **Integration (CI):** libmxl with test writers (tone per channel), nmos-cpp registry,
  IS-05 activation before the flow exists → `waiting` → running; N-1 output contains
  all but own channel (correlation check); WebRTC WHEP session established
  (headless client) and receives audio; AMWA IS-04-01, IS-05-01, IS-05-02,
  BCP-007-03-01.
- **MXL life-cycle tests:**
  - the writer of an input restarts (flow deleted, re-created with a new inode) → the
    input re-opens by itself;
  - a stalled writer → `input_stalled` and the state, then resumed;
  - an activation before the flow exists → `waiting` → running;
  - the mixer restarts → output flow ids unchanged, and a downstream reader keeps
    receiving.
- **Arrival-lag test:** an input written late on purpose (writer delayed by 20–40 ms) →
  `auto` delay settles, 0 missing samples afterwards.
- **Preview contract:** own MediaMTX (child started, path published, killed → restarted
  and published again) and shared MediaMTX (`PREVIEW_PUBLISH_URL` set, no child); a
  headless WHEP client receives audio; WHIP talkback reaches a strip.
- **Widgets:** `/widgets` JSON and CORS (listed origin only), widget pages with the CSP
  and no `X-Frame-Options`, 400/404/405; a framing check in a headless browser from an
  allowed and a refused origin.
- **Mirrored outputs (a multi-node setup, not CI; run by the maintainers):** an output replicated by mxl-fabrics-agent to a
  second node at the default commit size: full sample rate on the far side, 0 gaps.
- **Load test** for §16, documented, including CPU throttling counters
  (`nr_throttled` in `cpu.stat`) under a CPU limit.

---

## 18. Deployment

Pod network; MXL root `hostPath`; uid 1000; `/config` volume for show files.
- **WebRTC:** through the shared MediaMTX (`PREVIEW_*`, Appendix B.1), so normally no
  hostPort. Only the built-in MediaMTX fallback needs its ICE UDP port reachable
  (hostPort, plus the node IP in its ICE candidates, as mxl-webrtc-monitor does).
- **Real time:**
  - Scheduling is optional (`MIXER_RT_PRIORITY`, default off, needs `CAP_SYS_NICE`).
    The value MUST be **≤ 49**: the kernel's IRQ threads run at SCHED_FIFO 50, and a DSP
    thread above them starves interrupt handling (the platform runs its real-time
    functions at 49). Kubernetes `capabilities.add` only puts `SYS_NICE` into the
    bounding set of a non-root process, so the image carries it as a permitted file
    capability (`setcap cap_sys_nice+p`) and the mixer raises it into its effective set
    before any thread starts. Without it the mixer still starts (`SCHED_OTHER`, a
    warning, `dsp_realtime` 0).
  - **Guaranteed QoS with whole CPUs** (static CPU manager, exclusive cores) is the
    supported way to run the DSP thread on the platform. A Burstable pod with a CPU
    limit gets CFS throttling (§2).
  - Pin the DSP thread to one of the pod's CPUs, read from the affinity mask; never
    assume CPU 0 or any fixed number. The platform's static CPU manager gives pods
    arbitrary CPU sets. The DSP CPU is the last one whose SMT siblings are all in the
    pod (a whole core); request an even number of CPUs: 4 preferred; 2 is the minimum
    (not measured), and then the non-DSP threads run on the DSP CPU's sibling.
- **Compose demo:** registry, mxl-test-player (tones), the mixer, mxl-webrtc-monitor,
  MediaMTX; plus a two-instance demo for master/slave.
- **Kubernetes Deployment** that a platform can vendor (L3 production function).

---

## 19. Implementation order

0. **Milestone 0 — prerequisites (gate before any DSP work):**
   - `mxl-nmos` extracted from the Strom fork and released (separate prompt/repo);
     Strom switched to it with its NMOS and AMWA tests still green;
   - spike in this repo: `mxl-nmos` node with one MXL audio receiver and one sender
     on a real flow, passing AMWA IS-04-01, IS-05-01, IS-05-02, BCP-007-03-01;
   - spike: MXL `audio/float32` read and write from Rust on the pinned revision
     `218ddaa`, on the TAI block clock, with a measured block jitter.
   Record the results in `IMPLEMENTATION_PLAN.md` before continuing.
1. Skeleton, config, ops endpoints, metrics, CI, image; MXL I/O with TAI block loop.
2. Plan compiler and DSP core: gain, fader, pan, mute, matrix, buses, metering;
   NMOS receivers/senders; input patch.
3. EQ, filters, dynamics, de-esser, delay; delay compensation; true peak and loudness
   (EBU 3341/3342 tests).
4. Console UI, processing chain editor, routing matrix; snapshots and show files.
5. Control room: PFL/AFL, monitor paths, MXL monitor outputs, WebRTC monitoring and
   talkback.
6. VCA/DCA, mute groups, N-1 and group operations.
7. Control engine features: VAD, auto-level, auto-mix, ducking.
8. Logic editor and runtime.
9. Remote link master/slave.
10. Performance work and load tests.

**Release plan.** The scope is large. Each release is usable on its own, tested on hardware by the maintainers,
and documented for the platform (image digest, settings, ports, widgets; Appendix B.3):
- **1.0.0:** milestones 0–6 (matrix, DSP, console, control room with MXL and WebRTC
  monitoring and talkback, VCA, N-1), plus widgets `strip`, `fader-bank`, `loudness`,
  `monitor`, `talkback`, and tally/AFV.
- **1.1.0:** milestone 7 (VAD, auto-level, auto-mix, ducking).
- **1.2.0:** milestone 8 (logic editor).
- **1.3.0:** milestone 9 (master/slave).

Performance (milestone 10) is measured at every release, not only at the end.

## 20. Open points

- Channel and bus counts required for the first productions (sizing of §16).
- Which hardware control surface to support first (stage 2).
- Whether talkback from browsers needs authentication/roles.
- Real-time scheduling permissions on the platform nodes (`CAP_SYS_NICE`, priority ≤ 49).
- Default commit size for mirrored outputs (§4.3), to be measured with mxl-fabrics-agent.
- Whether the MediaMTX path meets the browser monitoring latency (§3); if not, the
  in-process WebRTC option.

---

## Appendix A — Platform contract G1–G14 (v1.0.0)

The target platform deploys the media functions on Kubernetes (RKE2) with Helm, pinned
by image digest. This appendix is the
contract as the sibling repos implemented it for their v1.0.0 releases; their READMEs
and specifications show working examples.

### A.0 How the platform runs media functions

- **Shared MXL root:** one tmpfs per node at `/Volumes/mxl`, mounted at the same path
  into every container (hostPath). It is the parent of the domain directories.
  - Every instance gets its own output domain directory `/Volumes/mxl/<instance>` and a
    stable domain id from the platform.
  - The fabrics agent mirrors flows between nodes as `mirror-*` sibling directories.
- **Identity:** uid/gid 1000, `supplementalGroups: [1000]`, no `hostIPC`.
- **Networking:** the pod network by default. Several instances of one function can run
  on the same node, each with its own ports.
- **NMOS:**
  - one static registry per platform: the Registration API on port P, the Query API on
    P+1, the Query WebSocket on P+2; DNS-SD is not used anywhere;
  - each instance gets `NMOS_SEED=<production>-<function>`, the same node label, and
    tags naming its production and function;
  - connections are made with IS-05 and BCP-007-03 (`mxl_domain_id`, `mxl_flow_id`).
- **Lifecycle:**
  - `production-up` waits for readiness, then makes the IS-05 connections;
  - `production-down` disables the receivers, sends SIGTERM, then checks that the
    function's NMOS node and MXL domain are gone;
  - `production-export` saves each function's configuration into git.
- **Web UIs** are reached through an HTTPS ingress under their own hostnames
  (`https://<instance>.<platform>.<domain>`).

### A.1 Guideline (each item MUST unless marked SHOULD; N/A only with a reason)

**G1 Configuration**
- Every setting comes from environment variables, optionally also from one JSON config
  file.
- Precedence: env, then file, then defaults. Unknown env variables are ignored; invalid
  values exit with code **78** and a clear message.
- Every setting is documented in one table (README or SPECIFICATION).
- State the app writes itself lives only under one configurable directory (default
  `/config`), which survives restarts when mounted.
- Secrets are never logged.

**G2 MXL domains**
- `MXL_DOMAIN_SCAN_PATH` (default `/Volumes/mxl`) is the parent of the domain
  directories. Input domains are discovered below it, mirrors included.
- `MXL_OUTPUT_DOMAIN_DIR` and `MXL_OUTPUT_DOMAIN_ID` set the function's own output
  domain. Create it if missing.
- If a `domain_def.json` already exists with a different id, log an error and don't
  overwrite it.
- A new `domain_def.json` carries `id`, `label`, `description` and `tags`.
  BCP-007-03's schema requires all four, and readers skip domains without a
  description.
- Never write into another function's domain; never rewrite your domain files on every
  start.
- `history_duration` is configurable (`MXL_HISTORY_DURATION_NS`, default 200 ms).

**G3 NMOS identity**
- `NMOS_SEED` derives every id deterministically (UUIDv5): node, device, sources,
  flows, senders, receivers, and the default output domain id. The same seed gives the
  same ids after a restart.
- `NMOS_LABEL` sets the node label (and the device label prefix).
- `NMOS_TAGS` (a JSON object of tag name → array of strings, e.g.
  `{"urn:x-example:production":["sport-sa"],"urn:x-example:function":["mix1"]}`) is added to the
  node and device. BCP-002 group hints stay.

**G4 Registry, no DNS-SD**
- `NMOS_REGISTRY_ADDRESS`, `NMOS_REGISTRY_PORT`; `NMOS_QUERY_ADDRESS` (default: the
  registry address) and `NMOS_QUERY_PORT` (default: registration port + 1).
- `NMOS_DNS_SD` defaults to `false` and then switches off **both** DNS-SD browsing and
  mDNS self-advertisement. No Avahi or D-Bus requirement when it is off.

**G5 Announce IP addresses, never names**
- Everything announced to other systems is an **IP address literal**: the IS-04 node
  `href`, `api.endpoints[].host`, IS-05 control hrefs, transport parameters, ICE
  candidates, and any address the UI offers for copying.
- The address comes from **`NMOS_HOST_ADDRESS`**: the pod IP on the pod network, the
  node IP on the host network. When unset, the first non-loopback IPv4 of the container.
- Never announce a hostname, pod name, Service DNS name, `0.0.0.0` or `127.0.0.1`.
- Exempt: browser URLs that must carry TLS names (e.g. `PREVIEW_WHEP_URL`).

**G6 Ports**
- Every listening port is configurable by env: web, NMOS (and its WebSocket at
  `NMOS_PORT`+1 if used), media and UI ports, including child processes you configure
  (e.g. the built-in MediaMTX).
- No hard-coded ports. Two instances on one host with distinct ports must work.
- If a port (TCP or UDP) cannot be bound, exit with code **75**.

**G7 Health and metrics**
- `/livez`: the process is alive; 503 when the DSP thread has not moved for 10 s
  (1.9.0). It never depends on the registry, inputs or peers.
- `/readyz`: 200 only when the function serves, its output flows existed and, with a
  registry configured, its node was registered at least once since the start (checked
  via the Query API or the registration response); 503 with the reason before. A
  registry lost later does not change the code (`nmos_registered` in the body and the
  metrics).
- `/metrics`: Prometheus text on the web port, prefix `mxl_audio_mixer_`.

**G8 Clean shutdown**
- On SIGTERM, within `SHUTDOWN_TIMEOUT_S` (default 10):
  1. stop media (fade outputs) and release the MXL writers and readers;
  2. deregister from the registry (an explicit DELETE of every resource, the node last);
  3. with `MXL_CLEANUP_ON_EXIT=true`, remove the function's own output domain directory
     (only its own; mirrors belong to the fabrics agent);
  4. exit with code **143**.
- Child processes (e.g. the built-in MediaMTX) and long jobs are stopped, not waited
  for.
- `MXL_CLEANUP_ON_EXIT` may default to false; the platform sets it to true.

**G9 IS-05 (BCP-007-03)**
- Senders report their active `mxl_domain_id` and `mxl_flow_id`.
- Receivers accept a staged PATCH with `sender_id`, `master_enable` and
  `transport_params`, with `activate_immediate` (and scheduled activations, TAI).
- `master_enable: false` stops reading cleanly. On a sender it stops the writing and
  removes that flow only (1.9.0); `true` writes the same flow id again. The state is
  kept over a restart, and IS-04, IS-05 and the disk agree. A sender takes only its own
  domain and flow id (`auto` and `null` stand for them); others are refused with 400. A format change keeps the staged and
  scheduled state.
- SHOULD (here: MUST): the active connections survive a restart (kept in the state
  directory).

**G10 Config export and import**
- `GET /api/v1/config/export` returns one JSON document (the show file).
- `POST /api/v1/config/import` accepts that document and restores the function's
  configuration.
- Secrets are left out unless explicitly requested; document it.

**G11 Image and CI**
- GitHub Actions builds, tests and pushes `ghcr.io/leeo86/mxl-audio-mixer` (a public
  package):
  - on `main`: `git-<sha7>` and `nightly-dev`;
  - on a `vX.Y.Z` tag: `X.Y.Z`, after all tests of that commit passed (no moving
    `X.Y` or `X` since 1.9.0).
- The runtime image runs as uid 1000.
- OCI labels: `org.opencontainers.image.source`, `.revision`, `.licenses`, **`.version`
  = the release version** (set it explicitly: otherwise the base image's label, e.g.
  Ubuntu's `24.04`, shows through), and `io.dmf.mxl.revision` = the MXL commit.
- Tags are never moved; example manifests reference only tags that exist.

**G12 Kubernetes example**
- `deploy/` shows the conventions above:
  - the pod network;
  - the standard env names;
  - probes on `/livez` and `/readyz`;
  - `terminationGracePeriodSeconds` > `SHUTDOWN_TIMEOUT_S`;
  - the MXL root hostPath and a writable `/config` volume;
  - no `hostIPC`, and capabilities only as needed.

**G13 Documentation**
- README: settings table, ports, exit codes (0, 75, 78, 143), the API list, how to run
  on the platform.
- `CHANGELOG.md`; `SPECIFICATION.md` matches the code; `IMPLEMENTATION_PLAN.md` records
  decisions and deviations.

**G14 Tests**
- Unit tests for configuration parsing and the new behaviour.
- An integration test: start → ready → SIGTERM → node deregistered and own domain
  removed (with `MXL_CLEANUP_ON_EXIT=true`).
- CI is green.

## Appendix B — Platform conventions added after v1.0.0

### B.1 Preview contract (browser audio and video previews)

The platform runs **one shared MediaMTX** per platform. Functions publish their previews
to it; browsers play them by WHEP (or HLS). Every function MUST also work **without** it.

| Setting | Meaning |
| --- | --- |
| `PREVIEW_PUBLISH_URL` | RTSP base URL of the shared MediaMTX (e.g. `rtsp://mediamtx.<ns>.svc:8554`). **Unset:** start a built-in MediaMTX as a supervised child process (restart with backoff), on the own port block (§14 G6), and publish there. |
| `PREVIEW_PATH_PREFIX` | Path prefix of every stream (default `mxl-audio-mixer`; the platform sets `<production>/<instance>`). Streams are `<prefix>/<stream>`. |
| `PREVIEW_WHEP_URL`, `PREVIEW_HLS_URL` | Public base URLs the browser uses. The UI builds `<base>/<prefix>/<stream>/whep` (WHIP: `/whip`). Unset with the built-in MediaMTX: derived from the page's host and the own ports. |
| `MEDIAMTX_API_URL` | Optional: the MediaMTX API, for reader counts (encode only what someone listens to). |

- Publishing: RTSP, with the publisher reopening by itself when MediaMTX goes away and
  comes back (every ~2 s). The UI's WHEP client reconnects by itself too (the sibling
  functions reconnect in about 2 s).
- The mode (`own`/`shared`), the publish state per stream and the child's restarts are
  shown in the status API, the UI and the metrics.
- Reference implementations: `mxl-webrtc-monitor` 1.3.x (`src/ops/mediamtx.cpp`, the
  supervisor) and `mxl-replay` 1.4.x.

### B.2 Widgets for operator screens

The platform's production designer embeds widgets of several functions on one operator
screen, as iframes.
- **`GET /widgets`** returns a JSON array of
  `{id, title, params (a JSON schema of the query), min_size {w, h}, version}`.
  - GET only (405 with `Allow: GET` otherwise).
  - CORS only for origins listed in `WIDGET_FRAME_ANCESTORS`, with `Vary: Origin`. The
    API's own CORS headers must not be added on top: two `Access-Control-Allow-Origin`
    values make browsers refuse it.
- **`GET /widget/<id>?<params>[&theme=dark|light|transparent]`** returns the widget
  page.
  - No app chrome; the API is same-origin.
  - The header `Content-Security-Policy: frame-ancestors <WIDGET_FRAME_ANCESTORS>`, and
    **no** `X-Frame-Options`.
  - A bad parameter → 400; an unknown id → 404.
- **`WIDGET_FRAME_ANCESTORS`** (default `'self'`): a CSP source list (e.g.
  `'self' https://designer.<domain>`). An invalid value exits with 78.
- **Messages:** the page posts `{type: "widget-ready"}` and
  `{type: "widget-size", w, h}` to its parent window.
- Reference implementations: `mxl-color-corrector` 1.1.x, `mxl-srt-gateway` 1.4.x,
  `mxl-test-player` 1.2.x, `mxl-webrtc-monitor` 1.3.x, `mxl-replay` 1.4.x.

### B.3 Release notes for the platform

Platform operators pin each release by digest. Every GitHub release states:
- the image tag and digest;
- every new or changed setting (with defaults), port and volume;
- widget ids and params;
- exit codes if changed;
- anything the platform must set;
- what was tested on hardware.

Changes to names, labels, ports or volumes are announced before the release, not after.
