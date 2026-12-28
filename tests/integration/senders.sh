#!/usr/bin/env bash
# IS-05 master_enable of the senders (BCP-007-03): false removes the output's flow, true
# writes the same flow again; the other outputs go on sample-exact. IS-04, IS-05, the
# status, the metric and the disk always agree, also over a restart and a format change.
# Also: another channel count is another flow id, the first one comes back with its format.
# shellcheck source=tests/integration/lib.sh
source "$(dirname "$0")/lib.sh"

FLOW=11111111-1111-4111-8111-111111111111
SETTINGS=(NMOS_SEED=it-senders MIXER_OUTPUTS='[{"label": "One", "key": "one"}]')
start_tone "$WORK/mxl/tones" "$FLOW" --channels 2
wait_until 10 "tone flow" test -d "$WORK/mxl/tones/$FLOW.mxl-flow"
start_mixer "${SETTINGS[@]}"
route 1 "$(domain_id "$WORK/mxl/tones")" "$FLOW"
wait_until 10 "input 1 running" is_state 1 running
settled 1
OWN=$(json "$WEB/api/v1/status" "d['mxl']['output_domain_dir']")
api POST /api/v1/strips '{"id": "vox", "name": "Vox", "format": "stereo", "patch": [{"input": 1, "channel": 1}, {"input": 1, "channel": 2}]}' >/dev/null
api POST /api/v1/buses '{"id": "main", "name": "Main", "format": "stereo"}' >/dev/null
api POST /api/v1/buses '{"id": "aux", "name": "Aux", "format": "stereo"}' >/dev/null
for b in main aux; do
    api PUT "/api/v1/sends/vox/$b" >/dev/null
    api PUT "/api/v1/outputs/$b" >/dev/null
done

out() { json "$WEB/api/v1/status" "[o for o in d['outputs'] if o['signal'] == '$1'][0]['$2']"; }
sender() { json "$WEB/api/v1/status" "[o for o in d['outputs'] if o['signal'] == '$1'][0]['nmos_sender_id']"; }
enable() { # <signal> <true|false>
    local code
    code=$(curl -s -o /dev/null -w '%{http_code}' -X PATCH -H 'content-type: application/json' \
        "$NMOS/x-nmos/connection/v1.2/single/senders/$(sender "$1")/staged" \
        -d "{\"master_enable\": $2, \"activation\": {\"mode\": \"activate_immediate\"}}")
    [[ "$code" == 200 ]] || fail "$1 master_enable $2: HTTP $code"
}
readable() { # <flow>: the samples of 0.1 s, 0 when one is missing
    "$PROBE_BIN" --domain "$OWN" --flow "$1" --seconds 0.1 --behind-ms 60 2>/dev/null |
        python3 -c "import json, sys; d = json.load(sys.stdin); print(d['samples'] if not d['failed_reads'] else 0)"
}
agrees() { # <signal> <true|false>: NMOS, status, metric and disk say the same
    local id flow want=$2 bit got
    id=$(sender "$1") flow=$(out "$1" mxl_flow_id)
    [[ "$want" == true ]] && bit=1 || bit=0
    got=$(json "$NMOS/x-nmos/connection/v1.2/single/senders/$id/active" "(d['master_enable'], d['transport_params'][0]['mxl_flow_id'])")
    [[ "$got" == "(${want^}, '$flow')" ]] || fail "$1: /active is $got, not $want $flow"
    got=$(json "$NMOS/x-nmos/connection/v1.2/single/senders/$id/staged" "(d['master_enable'], d['transport_params'][0]['mxl_flow_id'])")
    [[ "$got" == "(${want^}, '$flow')" ]] || fail "$1: /staged is $got, not $want $flow"
    got=$(json "$NMOS/x-nmos/node/v1.3/senders/$id" "d['subscription']['active']")
    [[ "$got" == "${want^}" ]] || fail "$1: subscription.active is $got, not $want"
    [[ "$(out "$1" nmos_enabled)" == "${want^}" ]] || fail "$1: the status does not say $want"
    grep -qxF "mxl_audio_mixer_sender_enabled{sender=\"$1\"} $bit" <<<"$(curl -fsS "$WEB/metrics")" || fail "$1: sender_enabled is not $bit"
    if [[ "$want" == true ]]; then
        [[ -f "$OWN/$flow.mxl-flow/data" ]] || fail "$1 is on, but its flow is not on the disk"
    else
        [[ ! -e "$OWN/$flow.mxl-flow" ]] || fail "$1 is off, but its flow is on the disk"
    fi
}
now_ms() { date +%s%3N; }

MAIN=$(out main mxl_flow_id)
AUX=$(out aux mxl_flow_id)
agrees main true
agrees aux true
agrees vout:one true

# Off with two readers attached, while another output is read sample by sample.
for n in 1 2; do
    "$PROBE_BIN" --domain "$OWN" --flow "$MAIN" --seconds 6 --behind-ms 60 >"$IT_OUT/senders-reader-$n.json" 2>&1 &
    PIDS+=($!)
done
sleep 0.5
errors=$(json "$WEB/api/v1/status" "[(o['signal'], o['errors']) for o in d['outputs'] if o['signal'] != 'main']")
(OUT_FLOW=$AUX probe 3 1:1:1 2:2:1) &
other=$!
sleep 0.5
start=$(now_ms)
enable main false
agrees main false
log "off after $(($(now_ms) - start)) ms with all checks"
agrees aux true
agrees vout:one true
enable main false
agrees main false
sleep 0.5
start=$(now_ms)
enable main true
first() { (($(readable "$MAIN") > 0)); }
wait_until 5 "samples of main" first
took=$(($(now_ms) - start))
((took < 1500)) || fail "main: the first samples only $took ms after master_enable true"
agrees main true
inode=$(stat -c %i "$OWN/$MAIN.mxl-flow/data")
enable main true
[[ "$(stat -c %i "$OWN/$MAIN.mxl-flow/data")" == "$inode" ]] || fail "true twice made the flow again"
wait "$other" || fail "the other output was disturbed"
[[ "$(json "$WEB/api/v1/status" "[(o['signal'], o['errors']) for o in d['outputs'] if o['signal'] != 'main']")" == "$errors" ]] || fail "errors on another output"
OUT_FLOW=$MAIN probe 1 1:1:1 2:2:1
pass "off with two readers, twice, and on again with the same id (samples read back after $took ms with a 60 ms probe); the other outputs sample-exact"
grep -q "sender_disabled.*client=.*127.0.0.1\|sender_disabled.*127.0.0.1" "$IT_OUT/senders-mixer.log" || fail "no log line sender_disabled with the client"
grep -q "sender_enabled" "$IT_OUT/senders-mixer.log" || fail "no log line sender_enabled"
pass "both changes are in the log with the client's address"

# Off, then a new format: it stays off, with the new flow id everywhere.
enable main false
enable vout:one false
api PUT /api/v1/outputs/main '{"format": "5.1"}' >/dev/null
agrees main false
SURROUND=$(out main mxl_flow_id)
[[ "$SURROUND" != "$MAIN" ]] || fail "6 channels have the flow id of 2 channels"
http_ok "$WEB/readyz" || fail "/readyz fails while a sender is off"
pass "off while the format changes: stays off, still ready"

# Off over a restart: no flow, not even for a moment.
rc=0
stop_mixer || rc=$?
[[ $rc == 143 ]] || fail "exit code $rc"
mkdir -p "$OWN"
(while :; do
    compgen -G "$OWN/*.mxl-flow" >>"$WORK/seen" || true
    sleep 0.02
done) &
watcher=$!
PIDS+=("$watcher")
start_mixer "${SETTINGS[@]}"
wait_until 10 "readiness" http_ok "$WEB/readyz"
wait_until 10 "input 1 running" is_state 1 running
kill "$watcher"
grep -q "$AUX" "$WORK/seen" || fail "the watcher saw no flow"
! grep -q "$SURROUND" "$WORK/seen" || fail "the flow that is off was there at the start"
agrees main false
agrees vout:one false
agrees aux true
[[ "$(out main mxl_flow_id)" == "$SURROUND" && "$(out aux mxl_flow_id)" == "$AUX" ]] || fail "a flow id changed at the restart"
enable main true
wait_until 5 "the 5.1 flow" test -f "$OWN/$SURROUND.mxl-flow/data"
agrees main true
[[ "$(python3 -c "import json; print(json.load(open('$OWN/$SURROUND.mxl-flow/flow_def.json'))['channel_count'])")" == 6 ]] || fail "the 5.1 flow has not 6 channels"
pass "off survives a restart; on makes the 5.1 flow"

# The first format has its flow id back; the 5.1 flow is gone.
api PUT /api/v1/outputs/main '{"format": "stereo"}' >/dev/null
[[ "$(out main mxl_flow_id)" == "$MAIN" ]] || fail "stereo again, but not with its first flow id"
agrees main true
[[ ! -e "$OWN/$SURROUND.mxl-flow" ]] || fail "the 5.1 flow is still there"
pass "stereo, 5.1, stereo: another flow id for 5.1, the first one again for stereo"

# Unpublished while off, then published again: a new output is on.
enable main false
api DELETE /api/v1/outputs/main >/dev/null
api PUT /api/v1/outputs/main >/dev/null
agrees main true
pass "an output published again is on"
pass senders
