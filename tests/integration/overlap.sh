#!/usr/bin/env bash
# Two instances with the same settings overlap (the old and the new one of an update),
# with MXL_CLEANUP_ON_EXIT=true: the end of one leaves the output domain to the one that
# runs; the last one removes it. A domain that is gone is made again.
# shellcheck source=tests/integration/lib.sh
source "$(dirname "$0")/lib.sh"

SETTINGS=(NMOS_SEED=it-overlap MXL_CLEANUP_ON_EXIT=true MIXER_OUTPUTS='[{"label": "One"}]')
start_mixer "${SETTINGS[@]}"
FIRST=$MIXER_PID
OWN=$(json "$WEB/api/v1/status" "d['mxl']['output_domain_dir']")
OUT_FLOW=$(json "$WEB/api/v1/virtual-outputs/1" "d['mxl_flow_id']")
# libmxl leaves a .mxl-tmp-* directory when a writer opens a flow that is there.
files() { (cd "$OWN" && find . -mindepth 1 -name '.mxl-tmp-*' -prune -o -mindepth 1 -printf '%P %i\n' | sort); }
before=$(files)
[[ "$before" == *"$OUT_FLOW.mxl-flow/data"* ]] || fail "no flow in the output domain: $before"

# The second one runs on other ports, then stops.
start_mixer "${SETTINGS[@]}" WEB_PORT=8191 NMOS_PORT=3343 MIXER_STATE_DIR="$WORK/state-2" \
    MEDIAMTX_RTSP_PORT=8965 MEDIAMTX_WHEP_PORT=8610 MEDIAMTX_ICE_UDP_PORT=8210
wait_until 30 "the second mixer" http_ok http://127.0.0.1:8191/readyz
rc=0
stop_mixer || rc=$?
[[ $rc == 143 ]] || fail "the second mixer: exit code $rc"
[[ "$(files)" == "$before" ]] || fail "the second mixer changed the domain of the first: $(files)"
grep -q domain_cleanup_skipped "$IT_OUT/overlap-mixer.log" || fail "no log line domain_cleanup_skipped"
probe 1 1:1:0
pass "the second instance stopped: the first goes on with the same files"

# The second one ends with 75, its web port is in use.
rc=0
env "${SETTINGS[@]}" HOST_ID=it NMOS_HOST_ADDRESS="$HOST_IP" MXL_DOMAIN_SCAN_PATH="$WORK/mxl" \
    WEB_PORT="${WEB##*:}" NMOS_PORT=3343 MIXER_STATE_DIR="$WORK/state-2" \
    "$MIXER_BIN" >>"$IT_OUT/overlap-mixer.log" 2>&1 || rc=$?
[[ $rc == 75 ]] || fail "a used web port: exit code $rc, not 75"
[[ "$(files)" == "$before" ]] || fail "the failed start changed the domain of the first: $(files)"
probe 1 1:1:0
pass "the second instance ended with 75: the first goes on with the same files"

# The domain goes away while the mixer runs: the next output makes it again.
id=$(domain_id "$OWN")
mv "$OWN" "$WORK/gone"
api POST /api/v1/buses '{"id": "main", "name": "Main", "format": "stereo"}' >/dev/null
api PUT /api/v1/outputs/main >/dev/null
[[ "$(domain_id "$OWN")" == "$id" && -f "$OWN/options.json" ]] || fail "the domain was not made again"
OUT_FLOW=$(json "$WEB/api/v1/outputs/main" "d['mxl_flow_id']")
wait_until 5 "the new flow" test -f "$OWN/$OUT_FLOW.mxl-flow/data"
sleep 0.5
probe 1 1:1:0
pass "a missing domain is made again with the next output"

MIXER_PID=$FIRST
rc=0
stop_mixer || rc=$?
[[ $rc == 143 ]] || fail "exit code $rc"
[[ ! -e "$OWN" ]] || fail "the last instance left its domain"
pass "the last instance removes the domain"
pass overlap
