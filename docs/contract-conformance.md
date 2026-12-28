# Contract conformance

The requirements of the media function contract 1.0 (ids without the prefix `MF-`) and
how this function meets them. Status: met, gap, not applicable. Evidence names the test
(`*.sh` in `tests/integration`), the file or the README section. "Checked on the image"
is a check by hand on the 1.7.3 image, not a test in CI.

144 met, 14 gaps, 20 not applicable. The PLT ids are duties of the platform.

| Id | Status | Evidence, or what is missing |
| --- | --- | --- |
| CON-1 | gap | See the gaps above |
| CON-2 | met | This table |
| CON-3 | met | This table |
| CON-4 | met | This table |
| CFG-1 | met | README "Settings"; `src/config.rs` |
| CFG-2 | met | unit tests of `src/config.rs` |
| CFG-3 | met | README "Settings"; `src/config.rs` |
| CFG-4 | met | exit 78 with the setting's name: unit tests, CI image smoke test (`WEB_PORT=abc`) |
| CFG-5 | gap | One table with name, default and meaning; it has no column for "needs a restart" (all of them do: they are read at the start) |
| CFG-6 | met | `STATE_DIR` and the older `MIXER_STATE_DIR` both work, two different values end the start (unit test in `src/config.rs`); there is no library and no API token |
| CFG-7 | met | `MIXER_LINK_TOKEN` is shown as `set`; webhook URLs are logged without credentials |
| CFG-8 | met | Starts without a network. The built-in preview, NMOS and webhooks are the only connections it makes |
| CFG-9 | met | Identity, addresses and ports are never read from the state directory |
| MXL-1 | met | `inputs.sh`; the same domain id in two directories: `replaced.sh` |
| MXL-2 | met | `lifecycle.sh` |
| MXL-3 | met | Not overwritten and not removed; exit 78 with `MXL_OUTPUT_DOMAIN_ID` set, else logged as an error: `lifecycle.sh` |
| MXL-4 | met | Writes only in `MXL_OUTPUT_DOMAIN_DIR`; with `MXL_OUTPUT_DOMAIN_ID` set and another id there it ends with 78 and writes nothing (`lifecycle.sh`). Without that setting it takes the id it finds, announces it and logs an error |
| MXL-5 | met | `lifecycle.sh` (checksum before and after) |
| MXL-6 | met | Runs in containers without a shared IPC namespace |
| MXL-7 | met | `audio/float32`, 48 kHz |
| MXL-8 | met | Another channel count than the first one is another flow id, the sender id stays: `mix.sh`, `senders.sh` |
| MXL-9 | met | `MXL_HISTORY_DURATION_NS`, 200 ms |
| MXL-10 | met | README "Shared memory" |
| MXL-11 | met | The hint is the commit size of the output, and a commit never has more samples: `src/mxlio/writer.rs`, `commit()` in `src/engine/dsp.rs` |
| MXL-12 | met | `replaced.sh`, `inputs.sh` |
| MXL-13 | met | `input_late_samples_total`, `input_missing_samples_total`, `input_reopens_total`; `inputs.sh` |
| MXL-14 | met | `MIXER_READ_OFFSET` and the extra delay per input |
| MXL-15 | met | `docker/Dockerfile`, `Cargo.toml` |
| MXL-16 | met | The commit is in the image label and in `GET /api/v1/status` |
| MXL-17 | met | Release notes (`docs/release-notes`) |
| MXL-18 | met | No MXL garbage collection is called |
| TIM-1 | met | `src/timing.rs` |
| TIM-2 | met | The DSP thread sleeps on `CLOCK_TAI` |
| TIM-3 | met | Error in the log, `timing_trusted` in `/readyz` and as a metric |
| TIM-4 | met | All outputs of a block are written with the index of their inputs (README "Outputs keep the input timestamps") |
| TIM-5 | met | README; `output_write_delay_ms`, `output_commit_lag_ms` |
| NMOS-1 | met | AMWA IS-04-01, IS-05-01, IS-05-02 in CI |
| NMOS-2 | met | AMWA BCP-007-03-01 in CI |
| NMOS-3 | met | `lifecycle.sh`, `vouts.sh` |
| NMOS-4 | met | Keys `in-<n>`, `out-<signal id>`, `out-vout:<key>`. An input's number and an unkeyed virtual output's number are its key |
| NMOS-5 | met | UUIDv5 of the seed |
| NMOS-6 | met | `src/config.rs`; checked on the image |
| NMOS-7 | met | Checked on the image: on node and device |
| NMOS-8 | met | `<label>:Audio` |
| NMOS-9 | met | README "The mix" (virtual outputs, published outputs, inputs) |
| NMOS-10 | met | Output labels that clash are refused (as before the contract), older ones and equal input labels are logged, listed in `label_clashes` and shown in the UI |
| NMOS-11 | gap | Changes are sent at once; the UI does not warn that planned connections use the label |
| NMOS-12 | met | `MIXER_INPUT_FLOWS`, `MIXER_OUTPUTS`. Published buses and strips come from the mix (documented) |
| NMOS-13 | met | README "Settings" |
| NMOS-14 | met | Off by default; no Avahi or D-Bus in the image |
| NMOS-15 | met | `lifecycle.sh`: registry stopped and started empty |
| NMOS-16 | met | `NMOS_HOST_ADDRESS`; checked on the image |
| NMOS-17 | met | AMWA tests; `src/config.rs` |
| NMOS-18 | met | `PREVIEW_WHEP_URL`, `PREVIEW_HLS_URL` |
| NMOS-19 | met | `mix.sh`, `vouts.sh`; the sender id is the same after a format change |
| NMOS-20 | met | AMWA IS-05-01; `inputs.sh` |
| NMOS-21 | met | `replaced.sh` |
| NMOS-22 | met | AMWA IS-05-02 |
| NMOS-23 | gap | A flow that is not there yet is accepted (`inputs.sh`). A domain that is not there yet is refused, with the reason |
| NMOS-24 | met | `lifecycle.sh`; `connections.json` is written on every change |
| NMOS-25 | met | The routing tab changes only the mixer's own receivers |
| NMOS-26 | met | `senders.sh`. Not covered: a PATCH with another `mxl_flow_id` on a sender is accepted and shown in `/active`, but the flow keeps its own id |
| NMOS-27 | met | An activation never waits for media |
| NET-1 | met | README "Ports and exit codes" |
| NET-2 | met | All ports are settings; `link.sh` runs two mixers on one host |
| NET-3 | met | `lifecycle.sh` |
| NET-4 | met | No host network needed; `deploy/k8s/deployment.yaml` |
| NET-5 | met | `TSL_ENABLE` is off by default |
| NET-6 | met | RTSP of the built-in MediaMTX on 127.0.0.1 |
| NET-7 | gap | Works behind HTTPS with `PREVIEW_WHEP_URL`. Without it the UI plays from the page's host and `MEDIAMTX_WHEP_PORT` |
| NET-8 | not applicable | No large uploads |
| HLT-1 | met | 503 when the DSP thread has not moved for 10 s: unit test in `src/ops.rs` |
| HLT-2 | met | `lifecycle.sh`; unit test in `src/ops.rs` |
| HLT-3 | met | No input or peer is part of it (`src/ops.rs`) |
| HLT-4 | met | Measured on the image with 16 inputs, 28 strips and two browsers: at most 3 ms. With 1200 idle connections on each HTTP port and 1024 file descriptors it answers too (`src/conns.rs`, unit tests) |
| HLT-5 | met | The web server starts after everything else is loaded; no long jobs at the start |
| HLT-6 | met | `lifecycle.sh`, `replaced.sh`; README "Ports and exit codes" |
| SHD-1 | met | `lifecycle.sh` |
| SHD-2 | met | `lifecycle.sh`; unit test in `src/mxlio/domain.rs` |
| SHD-3 | met | The built-in MediaMTX is stopped with the mixer |
| SHD-4 | met | Checked on the image: 9.8 s with a registry that does not answer (timeout 10 s), 1.2 s with one that is gone |
| SHD-5 | met | Checked on the image: SIGKILL, then a start. |
| SHD-6 | met | `strategy: Recreate` in `deploy/k8s/deployment.yaml` |
| STA-1 | met | `MIXER_STATE_DIR` |
| STA-2 | gap | No library, no recordings. Two generated files are in the state directory: `mediamtx.yml` and `input-delays.json` (README "State files") |
| STA-3 | met | README "State files" |
| STA-4 | met | `lifecycle.sh` |
| STA-5 | met | Temporary file, sync, rename: `src/state.rs` |
| STA-6 | met | No addresses, ports or paths in the state. Connections name domain and flow ids |
| STA-7 | met | README "The mix" (`mix.json.newer`); unit tests in `src/control.rs` |
| STA-8 | not applicable | No library |
| STA-9 | not applicable | No library |
| STA-10 | not applicable | No uploads of media |
| STA-11 | met | Checked by hand with a full volume: the old `mix.json` stays, the error is logged, the mixer goes on |
| STA-12 | met | A mixer plays nothing by itself; the saved mix is on air again after a restart, as intended for a mixer |
| STA-13 | met | The link token is never stored |
| EXP-1 | met | `GET /api/v1/config/export` |
| EXP-2 | met | `POST /api/v1/config/import` |
| EXP-3 | met | README "API": replaces inputs, mix and connections; not refused on air |
| EXP-4 | met | The settings in the export are for the record; the token is `set` |
| EXP-5 | not applicable | No media files |
| API-1 | met | README "API"; no OpenAPI document |
| API-2 | met | `GET /api/v1/events`; the DSP thread never waits for the web side |
| API-3 | met | `ui.sh` with two clients |
| API-4 | not applicable | No API token |
| API-5 | met | `GET /api/v1/status`, `build_info` |
| OBS-1 | met | CI image smoke test |
| OBS-2 | met | Checked on the image: every name starts with `mxl_audio_mixer_` |
| OBS-3 | met | README "Metrics" |
| OBS-4 | met | Labels are inputs, signals, paths and fixed words; the number of signals follows the mix |
| OBS-5 | met | `build_info` |
| OBS-6 | met | `timing_trusted` |
| OBS-7 | met | `dsp_realtime`; CI image smoke test |
| OBS-8 | met | `input_late_samples_total`, `input_missing_samples_total`, `dsp_deadline_misses_total`, output errors |
| OBS-9 | met | Counters only; the DSP thread takes no lock |
| OBS-10 | met | stderr with a level |
| OBS-11 | met | Checked on the image: every metric has a `# TYPE` line |
| PRV-1 | met | `preview.sh` |
| PRV-2 | met | `preview.sh` |
| PRV-3 | met | `src/preview` |
| PRV-4 | met | README "Listening in the browser" |
| PRV-5 | gap | With `PREVIEW_WHEP_URL` yes. For the built-in server the UI builds the address (see NET-7) |
| PRV-6 | met | Opus, one encoder per stream |
| PRV-7 | met | `preview.sh` |
| PRV-8 | met | `preview.sh`: the child is killed and comes back |
| WID-1 | met | `widgets.sh` |
| WID-2 | met | `widgets.sh` |
| WID-3 | met | `widgets.sh` |
| WID-4 | met | `widgets.sh` |
| WID-5 | met | `widgets.sh` |
| WID-6 | met | `web/src/components/WidgetPage.vue` |
| WID-7 | gap | Not tested for every widget |
| WID-8 | gap | Usable by touch; some buttons are smaller than 44 px |
| WID-9 | gap | It reconnects; that old state is clearly marked is not tested |
| WID-10 | met | No dangerous actions in the widgets |
| WID-11 | met | There is no login |
| WID-12 | met | README "Widgets" |
| TAL-1 | met | `tally.sh` (UDP and TCP) |
| TAL-2 | not applicable | Not a vision mixer |
| TAL-3 | not applicable | Not a vision mixer |
| TAL-4 | not applicable | Not a vision mixer |
| TAL-5 | not applicable | Not a vision mixer |
| TAL-6 | met | `TSL_UDP_PORT`, `TSL_MAP`; README "Tally and audio-follows-video" |
| TAL-7 | gap | An output is a mix; which inputs are in it is in `GET /api/v1/mix`, but it is not documented as a way to follow tally |
| SEC-1 | met | uid 1000; checked on the image with another uid and gid |
| SEC-2 | met | Checked on the image: `--cap-drop ALL`, `no-new-privileges`. `SYS_NICE` only for real time (README "Real time") |
| SEC-3 | met | Checked on the image: read-only root, `/config`, the MXL root and `/tmp`; the mixer writes nothing to `/tmp` |
| SEC-4 | not applicable | It writes flows |
| SEC-5 | gap | An imported show is limited in size, but it is held in memory |
| RES-1 | gap | Measured loads are in `IMPLEMENTATION_PLAN.md`, not in the README |
| RES-2 | met | `src/timing.rs` |
| RES-3 | not applicable | No memory checks |
| RES-4 | met | No CPU features beyond x86-64 are assumed; ONNX Runtime detects its own |
| RES-5 | met | README "CPUs" |
| RES-6 | met | README "Shared memory" |
| RT-1 | met | `MIXER_RT_PRIORITY` is off by default |
| RT-2 | met | 1 to 49 |
| RT-3 | met | `docker/Dockerfile`; CI image smoke test |
| RT-4 | met | Checked on the image without `SYS_NICE` |
| RT-5 | gap | The mixer's own code does neither. A read of samples that are not there yet makes libmxl call `stat()` and build a path in the DSP thread |
| GPU-1 | met | README "Run" |
| GPU-2 | not applicable | No GPU |
| GPU-3 | not applicable | No GPU |
| CLS-1 | not applicable | A production function |
| CLS-2 | not applicable | A production function |
| CLS-3 | not applicable | A production function |
| CLS-4 | not applicable | A production function |
| CLS-5 | not applicable | A production function |
| CLS-6 | not applicable | A production function |
| REL-1 | met | The version tag is refused if it exists; no moving tags beside it (`publish.yml`) |
| REL-2 | met | `CHANGELOG.md` |
| REL-3 | met | `publish.yml`; checked on the image |
| REL-4 | met | `publish.yml` builds a tag only after all jobs of `ci.yml` passed on it |
| REL-5 | met | `lifecycle.sh` |
| REL-6 | met | This repository; `THIRD_PARTY_LICENSES.md` |
| REL-7 | met | Addresses are documentation addresses |
| REL-8 | met | `docs/release-notes` |
| REL-9 | met | "Upgrade and rollback" in the release notes |
