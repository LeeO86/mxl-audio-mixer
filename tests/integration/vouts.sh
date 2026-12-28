#!/usr/bin/env bash
# 1.5.0 C7, C2, C3: virtual outputs (MIXER_OUTPUTS) are MXL flows and NMOS senders
# with stable ids from the start, silent until a source is picked; a bus, a strip's
# direct out, a monitor and an input straight through feed them (up- and down-mixed
# to the flow's format); a restart keeps the flow ids and the sources. Inputs: the
# audio flows are listed, an input is routed through its own IS-05 receiver, and it
# shows the name of what is connected (the MXL flow's label without a registry).
# shellcheck source=tests/integration/lib.sh
source "$(dirname "$0")/lib.sh"

FLOW=12121212-1212-4121-8121-121212121212
DOMAIN=34343434-3434-4343-8343-343434343434
start_tone "$WORK/mxl/tones" "$FLOW" --domain-id "$DOMAIN" --channels 2
wait_until 10 "tone flow" test -d "$WORK/mxl/tones/$FLOW.mxl-flow"
OUTPUTS='[{"key": "pgm", "label": "PGM", "format": "5.1"}, {"label": "Clean"}, {"format": "mono"}]'
start_mixer NMOS_SEED=it-vouts MIXER_OUTPUTS="$OUTPUTS"

# C3: the flows, and a route through the input's own receiver.
[[ "$(json "$WEB/api/v1/flows" "[f['label'] for f in d if f['flow_id'] == '$FLOW'][0]")" == "Test tone" ]] || fail "the tone flow is not listed"
api PUT /api/v1/inputs/1/route "{\"flow_id\": \"$FLOW\", \"domain_id\": \"$DOMAIN\"}" >/dev/null
wait_until 5 "input 1 running" is_state 1 running
[[ "$(json "$NMOS/x-nmos/connection/v1.2/single/receivers/$(json "$NMOS/x-nmos/node/v1.3/receivers" "[r['id'] for r in d if r['label'] == 'Input 1'][0]")/active" "d['transport_params'][0]['mxl_flow_id']")" == "$FLOW" ]] || fail "the receiver's active flow"
pass "flows listed; input 1 routed through IS-05"
# C2: the connected name (the MXL flow's label here, no registry).
connected() { [[ "$(input 1 connected_label)" == "Test tone" ]]; }
wait_until 5 "connected label" connected
pass "input 1 shows what is connected: Test tone"

[[ "$(json "$WEB/api/v1/virtual-outputs" "len(d)")" == 3 ]] || fail "three virtual outputs"
[[ "$(json "$WEB/api/v1/virtual-outputs/3" "d['label'] + ' ' + d['format']")" == "Output 3 mono" ]] || fail "defaults of slot 3"
[[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "d['slot']")" == 1 ]] || fail "PGM by its key"
# A keyed virtual output is not listed as a published one (the graph and routing tabs filter on it).
[[ "$(json "$WEB/api/v1/status" "sorted((o['signal'], o['virtual_output']) for o in d['outputs'] if o['signal'].startswith('vout:'))")" == "[('vout:2', 2), ('vout:3', 3), ('vout:pgm', 1)]" ]] || fail "virtual_output of the virtual outputs in the status"
OWN=$(json "$WEB/api/v1/status" "d['mxl']['output_domain_dir']")
PGM=$(json "$WEB/api/v1/virtual-outputs/1" "d['mxl_flow_id']")
CLEAN=$(json "$WEB/api/v1/virtual-outputs/2" "d['mxl_flow_id']")
SENDER=$(json "$WEB/api/v1/virtual-outputs/1" "d['nmos_sender_id']")
[[ -d "$OWN/$PGM.mxl-flow" && -d "$OWN/$CLEAN.mxl-flow" ]] || fail "no MXL flows for the virtual outputs"
[[ "$(json "$NMOS/x-nmos/node/v1.3/senders/$SENDER" "d['label']")" == PGM ]] || fail "the NMOS sender of PGM"
# The ids are the formulas the platform derives from NMOS_SEED.
python3 - "$PGM" "$SENDER" <<'EOF' || fail "the ids are not UUIDv5 of NMOS_SEED"
import sys, uuid
ns = uuid.UUID("8c76aff5-a8f9-53ce-97d0-766f1074b699")
node = uuid.uuid5(ns, "it-vouts")
assert sys.argv[1] == str(uuid.uuid5(ns, "it-vouts/output/vout:pgm/mxl-flow")), sys.argv[1]
assert sys.argv[2] == str(uuid.uuid5(node, "sender:out-vout:pgm")), sys.argv[2]
EOF
pass "3 virtual outputs: MXL flows and NMOS senders with stable ids"

# Silent before it has a source.
OUT_FLOW=$CLEAN
probe 1 1:1:0 2:1:0
pass "Clean without a source: silence (the flow runs)"

api POST /api/v1/strips '{"id": "vox", "name": "Vox", "format": "mono", "patch": [{"input": 1, "channel": 1}]}' >/dev/null
api POST /api/v1/buses '{"id": "main", "name": "Main", "format": "stereo"}' >/dev/null
api PUT /api/v1/sends/vox/main >/dev/null
api PUT /api/v1/virtual-outputs/2 '{"source": {"signal": "main"}}' >/dev/null
sleep 0.2
probe 1 1:1:0.70710677 2:1:0.70710677
pass "Clean from the main bus"
api PUT /api/v1/virtual-outputs/2 '{"source": {"signal": "vox"}}' >/dev/null
sleep 0.2
probe 1 1:1:0.70710677 2:1:0.70710677
pass "Clean from the vox direct out (mono into stereo, −3 dB)"
api PATCH /api/v1/strips/vox '{"mute": true}' >/dev/null
sleep 0.5
probe 1 1:1:0 2:1:0
api PATCH /api/v1/strips/vox '{"mute": false}' >/dev/null
pass "a muted strip's direct out is silent"
api PUT /api/v1/virtual-outputs/2 '{"source": {"input": 1}}' >/dev/null
sleep 0.2
probe 1 1:1:1 2:2:1
pass "Clean from input 1 straight through"
OUT_FLOW=$PGM
api PUT /api/v1/virtual-outputs/1 '{"source": {"signal": "main"}}' >/dev/null
sleep 0.2
probe 1 1:1:0.70710677 2:1:0.70710677 3:1:0 4:1:0 5:1:0 6:1:0
pass "PGM (5.1) from the stereo main bus: L, R; the rest silent"
api POST /api/v1/monitors '{"id": "cr", "name": "CR", "kind": "speakers", "format": "stereo", "source": {"signal": "main"}, "follows_solo": true, "level_db": -6.0206}' >/dev/null
api PUT /api/v1/virtual-outputs/1 '{"source": {"monitor": "cr"}}' >/dev/null
[[ "$(json "$WEB/api/v1/virtual-outputs/1" "d['source']['monitor']")" == cr ]] || fail "monitor source"
pass "PGM from the control-room monitor"

# A late DSP thread (a busy or shared CPU) sends its blocks late, not as silence: the
# mixer is stopped for 8 ms, 20 times during a probe. The probe reads 20 ms behind the
# offset the output needs anyway and waits up to 5 ms: a later commit is a failed read. The
# input's fixed delay keeps a late tone writer out of it; a stop the machine made
# longer than the 20 ms of catch-up shows as a miss: measure again.
OUT_FLOW=$CLEAN
api PUT /api/v1/virtual-outputs/2 '{"source": {"signal": "main"}}' >/dev/null
api PATCH /api/v1/inputs/1 '{"extra_delay": 20}' >/dev/null
sleep 0.5
write_delay=$(curl -fsS "$WEB/metrics" | sed -n 's/^mxl_audio_mixer_output_write_delay_ms{output="vout:2"} //p')
behind=$(python3 -c "print(round($write_delay + 20))")
for attempt in 1 2 3 4 5; do
    before=$(glitches)
    python3 - "$MIXER_PID" <<'EOF2' &
import os, signal, sys, time
time.sleep(0.5)
for _ in range(20):
    os.kill(int(sys.argv[1]), signal.SIGSTOP)
    time.sleep(0.008)
    os.kill(int(sys.argv[1]), signal.SIGCONT)
    time.sleep(0.1)
EOF2
    stopper=$!
    out=$("$PROBE_BIN" --domain "$OWN" --flow "$CLEAN" --seconds 3 --behind-ms "$behind" --expect 1:1:0.70710677)
    wait "$stopper"
    echo "$out" >>"$IT_OUT/vouts-probe.log"
    lost=$(($(glitches) - before))
    bad=$(python3 -c "import json, sys; d = json.loads(sys.argv[1]); print(d['checks'][0]['bad_samples'] + d['failed_reads'])" "$out")
    [[ "$bad" == 0 ]] && break
    ((attempt < 5 && lost != 0)) || fail "a late DSP thread: $bad bad samples or late reads on the output ($lost blocks skipped)"
done
grep -q 'DSP thread late' "$IT_OUT/vouts-mixer.log" || fail "no log line about the late DSP thread"
longest=$(curl -fsS "$WEB/metrics" | sed -n 's/^mxl_audio_mixer_dsp_longest_stall_seconds //p')
python3 -c "import sys; sys.exit(not 0.004 <= $longest < 5)" || fail "dsp_longest_stall_seconds is $longest after stops of 8 ms"
api PATCH /api/v1/inputs/1 '{"extra_delay": "auto"}' >/dev/null
pass "20 stops of 8 ms: no sample lost $behind ms behind (write delay $write_delay ms + 20), logged, longest stall $longest s"

# The monitor's two feeds (C6), with a PFL pressed: clean stays the main bus,
# speaker has the monitor's level and follows the solo.
OUT_FLOW=$CLEAN
api PUT /api/v1/virtual-outputs/2 '{"source": {"monitor": "cr"}}' >/dev/null
sleep 0.5
probe 1 1:1:0.70710677 2:1:0.70710677
api PUT /api/v1/virtual-outputs/2 '{"source": {"monitor": "cr", "feed": "speaker"}}' >/dev/null
sleep 0.5
probe 1 1:1:0.35355338 2:1:0.35355338
api POST /api/v1/strips '{"id": "spot", "format": "mono", "patch": [{"input": 1, "channel": 2}]}' >/dev/null
api PUT /api/v1/solo/spot '{"kind": "pfl"}' >/dev/null
sleep 0.5
out=$("$PROBE_BIN" --domain "$OWN" --flow "$CLEAN" --seconds 1 --expect 1:1:0.35355338)
python3 - "$out" <<'EOF2' || fail "the speaker feed did not follow the PFL: $out"
import json, sys
assert json.loads(sys.argv[1])["checks"][0]["max_error"] > 1e-3
EOF2
api PUT /api/v1/virtual-outputs/2 '{"source": {"monitor": "cr"}}' >/dev/null
sleep 0.5
probe 1 1:1:0.70710677 2:1:0.70710677
curl -fsS -X DELETE "$WEB/api/v1/solo" >/dev/null
curl -fsS -X DELETE "$WEB/api/v1/strips/spot"
pass "monitor feeds: clean is the main bus under a PFL, speaker has the level and follows the PFL"

# Bad sources are refused; a deleted signal silences its outputs.
code=$(curl -s -o /dev/null -w '%{http_code}' -X PUT -H 'content-type: application/json' "$WEB/api/v1/virtual-outputs/2" -d '{"source": {"signal": "nope"}}')
[[ "$code" == 400 ]] || fail "an unknown signal answered $code"
code=$(curl -s -o /dev/null -w '%{http_code}' -X PUT -H 'content-type: application/json' "$WEB/api/v1/virtual-outputs/2" -d '{"source": {"signal": "main", "monitor": "cr"}}')
[[ "$code" == 400 ]] || fail "a mixed source answered $code"
code=$(curl -s -o /dev/null -w '%{http_code}' -X PUT -H 'content-type: application/json' "$WEB/api/v1/virtual-outputs/9" -d '{"source": null}')
[[ "$code" == 404 ]] || fail "slot 9 answered $code"
api PUT /api/v1/virtual-outputs/2 '{"source": {"signal": "vox"}}' >/dev/null
curl -fsS -X DELETE "$WEB/api/v1/strips/vox"
[[ "$(json "$WEB/api/v1/virtual-outputs/2" "d['source']")" == None ]] || fail "the deleted strip still feeds Clean"
# Read once: `curl | grep -q` fails under pipefail when grep stops before curl is done.
metrics=$(curl -fsS "$WEB/metrics")
grep -q '^mxl_audio_mixer_virtual_output_routed{slot="1",output="pgm",label="PGM"} 1$' <<<"$metrics" || fail "metric virtual_output_routed"
api PUT /api/v1/virtual-outputs/3 '{"source": {"input": 1, "format": "stereo"}}' >/dev/null
pass "bad sources refused, a deleted strip leaves silence, metrics"

# 1.5.1: the outputs keep their inputs' timestamps. A ramp (each sample tells
# its index) on input 2, written 30 ms late (a batched or mirrored input: its
# automatic delay is about 30 ms): straight through, through a bus at −6 dB and
# through a bus limiter (1.5 ms look-ahead, compensated) it leaves at the index
# it was read from, while the published write delay covers the delay.
RAMP=56565656-5656-4565-8565-565656565656
start_tone "$WORK/mxl/tones" "$RAMP" --domain-id "$DOMAIN" --channels 2 --ramp --delay-ms 30
wait_until 10 "ramp flow" test -d "$WORK/mxl/tones/$RAMP.mxl-flow"
api PUT /api/v1/inputs/2/route "{\"flow_id\": \"$RAMP\", \"domain_id\": \"$DOMAIN\"}" >/dev/null
wait_until 5 "input 2 running" is_state 2 running
settled 2
shift_of() { # <gain>: probe Clean for the ramp; prints the probe's ramp result
    local out
    out=$("$PROBE_BIN" --domain "$OWN" --flow "$CLEAN" --seconds 1 --behind-ms 100 --ramp "$1")
    echo "$out" >>"$IT_OUT/vouts-probe.log"
    python3 - "$out" <<'EOF2' || fail "index shift: $out"
import json, sys
d = json.loads(sys.argv[1])
r = d["ramp"]
assert d["failed_reads"] == 0 and r["samples"] > 40000, d
assert abs(r["shift_samples"]) <= 1 and r["at_median"] > 0.99, r
print(f"shift {r['shift_samples']} samples ({r['at_median']:.3f} at it)")
EOF2
}
delay=$(input 2 effective_delay_ms)
api PUT /api/v1/virtual-outputs/2 '{"source": {"input": 2}}' >/dev/null
sleep 0.5
got=$(shift_of 1)
wd=$(json "$WEB/api/v1/virtual-outputs/2" "d['write_delay_ms']")
python3 -c "exit(0 if $wd >= $delay + 4 else 1)" || fail "write delay $wd ms below the input's $delay ms + 4"
grep -q "^mxl_audio_mixer_output_write_delay_ms{output=\"vout:2\"} " <<<"$(curl -fsS "$WEB/metrics")" || fail "metric output_write_delay_ms"
pass "input 2 straight through keeps its index: $got; input delay $delay ms, write delay $wd ms"
api POST /api/v1/strips '{"id": "ramp", "format": "stereo", "patch": [{"input": 2, "channel": 1}, {"input": 2, "channel": 2}]}' >/dev/null
api POST /api/v1/buses '{"id": "rb", "name": "Ramp bus", "format": "stereo", "fader_db": -6.0206}' >/dev/null
api PUT /api/v1/sends/ramp/rb >/dev/null
api PUT /api/v1/virtual-outputs/2 '{"source": {"signal": "rb"}}' >/dev/null
sleep 0.5
pass "through a bus at −6 dB: $(shift_of 0.5)"
api POST /api/v1/buses/rb/chain '{"id": "lim", "type": "limiter", "ceiling_db": 0, "release_ms": 50, "lookahead_ms": 1.5, "true_peak": false}' >/dev/null
sleep 0.5
wd2=$(json "$WEB/api/v1/virtual-outputs/2" "d['write_delay_ms']")
python3 -c "exit(0 if abs($wd2 - $wd - 1.5) < 0.05 else 1)" || fail "write delay $wd2 ms, not $wd + 1.5"
pass "through a 1.5 ms look-ahead limiter (compensated): $(shift_of 0.5); write delay $wd2 ms"
curl -fsS -X DELETE "$WEB/api/v1/strips/ramp"
curl -fsS -X DELETE "$WEB/api/v1/buses/rb"

# A restart with other outputs: PGM (keyed) moved to slot 2 keeps its flow id
# and its source; Clean is mono now; output 3 is gone, its source kept, silent.
rc=0
stop_mixer || rc=$?
[[ $rc == 143 ]] || fail "exit code $rc"
start_mixer NMOS_SEED=it-vouts MIXER_OUTPUTS='[{"label": "Clean", "format": "mono"}, {"key": "pgm", "label": "PGM", "format": "5.1"}]'
[[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "d['slot']")" == 2 ]] || fail "PGM is not slot 2"
[[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "d['mxl_flow_id']")" == "$PGM" ]] || fail "PGM changed its flow id"
[[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "d['source']['monitor']")" == cr ]] || fail "PGM lost its source"
CLEAN=$(json "$WEB/api/v1/virtual-outputs/1" "d['mxl_flow_id']")
[[ "$(python3 -c "import json; print(json.load(open('$OWN/$CLEAN.mxl-flow/flow_def.json'))['channel_count'])")" == 1 ]] || fail "Clean is not mono"
[[ "$(json "$WEB/api/v1/mix" "[r['output'] for r in d['virtual_outputs']]")" == "['pgm', '3']" ]] || fail "the source of output 3 was not kept"
wait_until 5 "input 1 running again" is_state 1 running
pass "a restart with other outputs: keyed PGM keeps its flow id and source, Clean mono, output 3's source kept"

# Deleting the monitor silences PGM.
curl -fsS -X DELETE "$WEB/api/v1/monitors/cr"
[[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "d['source']")" == None ]] || fail "the deleted monitor still feeds PGM"
pass "a deleted monitor leaves silence"

# D4: a logic route block puts input 1 straight on PGM (by its key) while its soft key is
# held, and clears it when released; a source chosen meanwhile by hand stays.
api POST /api/v1/logic '{"id": "route", "name": "Route", "blocks": [{"id": "key", "type": "button"}, {"id": "r", "type": "set-route", "input": 1, "output": "pgm"}], "wires": [{"from_block": "key", "from_port": "out", "to_block": "r", "to_port": "in"}]}' >/dev/null
routed() { [[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "d['source']")" == "$1" ]]; }
api PUT /api/v1/logic/route/buttons/key '{"pressed": true}' >/dev/null
wait_until 5 "PGM from input 1" routed "{'input': 1}"
api PUT /api/v1/logic/route/buttons/key '{"pressed": false}' >/dev/null
wait_until 5 "PGM cleared" routed None
api PUT /api/v1/logic/route/buttons/key '{"pressed": true}' >/dev/null
wait_until 5 "PGM from input 1 again" routed "{'input': 1}"
api PUT /api/v1/virtual-outputs/pgm '{"source": {"signal": "main"}}' >/dev/null
api PUT /api/v1/logic/route/buttons/key '{"pressed": false}' >/dev/null
sleep 0.5
[[ "$(json "$WEB/api/v1/virtual-outputs/pgm" "(d['source'] or {}).get('signal')")" == main ]] || fail "the route block cleared a source chosen by hand"
curl -fsS -X DELETE "$WEB/api/v1/logic/route"
pass "logic route block: input 1 on PGM (key) while held, cleared on release, a hand-chosen source stays"

rc=0
stop_mixer || rc=$?
[[ $rc == 143 ]] || fail "exit code $rc"
pass vouts
