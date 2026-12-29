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

# Only its own ids (BCP-007-03): a PATCH with others is refused and changes nothing.
patch() { # <signal> <body>: the HTTP code
    curl -s -o "$WORK/patch.json" -w '%{http_code}' -X PATCH -H 'content-type: application/json' \
        "$NMOS/x-nmos/connection/v1.2/single/senders/$(sender "$1")/staged" -d "$2"
}
ids() { # <master_enable> <domain JSON> <flow JSON>
    echo "{\"master_enable\": $1, \"transport_params\": [{\"mxl_domain_id\": $2, \"mxl_flow_id\": $3}], \"activation\": {\"mode\": \"activate_immediate\"}}"
}
DOMAIN=$(domain_id "$OWN")
[[ "$(json "$NMOS/x-nmos/connection/v1.2/single/senders/$(sender main)/constraints" "(d[0]['mxl_domain_id']['enum'], d[0]['mxl_flow_id']['enum'])")" == "(['$DOMAIN'], ['$MAIN'])" ]] || fail "/constraints does not name only the own ids"
staged() { curl -fsS "$NMOS/x-nmos/connection/v1.2/single/senders/$(sender "$1")/staged"; }
before=$(staged main)
while read -r domain flow; do
    for mode in '{"mode": "activate_immediate"}' '{"mode": "activate_scheduled_relative", "requested_time": "1:0"}' none; do
        body=$(ids false "$domain" "$flow" | python3 -c "
import json, sys
d = json.load(sys.stdin)
del d['activation']
if sys.argv[1] != 'none':
    d['activation'] = json.loads(sys.argv[1])
print(json.dumps(d))" "$mode")
        code=$(patch main "$body")
        [[ "$code" == 400 ]] || fail "a sender with the ids $domain $flow, activation $mode: HTTP $code"
        grep -q "$MAIN\|$DOMAIN" "$WORK/patch.json" || fail "the answer does not name the right id: $(cat "$WORK/patch.json")"
        [[ "$(staged main)" == "$before" ]] || fail "a refused PATCH changed /staged: $(staged main)"
        agrees main true
    done
done <<EOF2
"$DOMAIN" "$SURROUND"
"$(domain_id "$WORK/mxl/tones")" "$MAIN"
"$(domain_id "$WORK/mxl/tones")" null
EOF2
# Bulk: only the entry with a foreign id is refused.
codes=$(curl -fsS -X POST -H 'content-type: application/json' "$NMOS/x-nmos/connection/v1.2/bulk/senders" \
    -d "[{\"id\": \"$(sender main)\", \"params\": $(ids false null "\"$SURROUND\"")}, {\"id\": \"$(sender aux)\", \"params\": $(ids true null null)}]" |
    python3 -c "import json, sys; d = json.load(sys.stdin); print([r['code'] for r in d], '$MAIN' in d[0]['debug'])")
[[ "$codes" == "[400, 200] True" ]] || fail "bulk with one foreign id: $codes"
[[ "$(staged main)" == "$before" ]] || fail "a refused bulk entry changed /staged"
agrees main true
agrees aux true
# The control href ends with "/": a client that adds "/single/..." sends "v1.2//single/...".
slashes="$NMOS/x-nmos/connection/v1.2/"
[[ "$(json "$slashes/single/senders//$(sender main)/constraints/" "d[0]['mxl_flow_id']['enum']")" == "['$MAIN']" ]] || fail "/constraints with a double slash does not name the own id"
for body in "$(ids false null "\"$SURROUND\"")" "{\"transport_params\": [{\"mxl_flow_id\": \"$SURROUND\"}]}"; do
    code=$(curl -s -o /dev/null -w '%{http_code}' -X PATCH -H 'content-type: application/json' "$slashes/single/senders/$(sender main)/staged" -d "$body")
    [[ "$code" == 400 ]] || fail "a foreign id over a path with a double slash: HTTP $code for $body"
    [[ "$(staged main)" == "$before" ]] || fail "a refused PATCH with a double slash changed /staged"
done
codes=$(curl -fsS -X POST -H 'content-type: application/json' "$slashes/bulk//senders" \
    -d "[{\"id\": \"$(sender main)\", \"params\": $(ids false null "\"$SURROUND\"")}]" | python3 -c "import json, sys; print([r['code'] for r in json.load(sys.stdin)])")
[[ "$codes" == "[400]" && "$(staged main)" == "$before" ]] || fail "bulk with a double slash: $codes"
agrees main true
for own in null '"auto"'; do
    code=$(patch main "$(ids false "$own" "$own")")
    [[ "$code" == 200 && ! -e "$OWN/$MAIN.mxl-flow" ]] || fail "off with $own: HTTP $code"
    [[ "$(json "$NMOS/x-nmos/connection/v1.2/single/senders/$(sender main)/active" "(d['master_enable'], d['transport_params'][0]['mxl_flow_id'], d['transport_params'][0]['mxl_domain_id'])")" == "(False, '$MAIN', '$DOMAIN')" ]] || fail "off with $own: /active is wrong"
    code=$(patch main "$(ids true "$own" "$own")")
    [[ "$code" == 200 && -e "$OWN/$MAIN.mxl-flow" ]] || fail "on with $own: HTTP $code"
done
code=$(patch main "$(ids true "\"${DOMAIN^^}\"" "\"${MAIN^^}\"")")
[[ "$code" == 200 ]] || fail "the own ids in capitals: HTTP $code"
agrees main true
pass "foreign ids: 400 with the right one, /staged and /active as before (at once, scheduled, only staged, bulk, with a double slash in the path); null, auto and the own ids are taken"

# A scheduled "off" is not lost when the format changes before its time.
code=$(patch main '{"master_enable": false, "activation": {"mode": "activate_scheduled_relative", "requested_time": "2:0"}}')
[[ "$code" == 202 ]] || fail "scheduled off: HTTP $code"
api PUT /api/v1/outputs/main '{"format": "5.1"}' >/dev/null
[[ "$(out main nmos_enabled)" == True ]] || fail "the format change switched the output off"
[[ "$(json "$NMOS/x-nmos/connection/v1.2/single/senders/$(sender main)/staged" "(d['master_enable'], d['activation']['mode'])")" == "(False, 'activate_scheduled_relative')" ]] || fail "the scheduled off is gone from /staged"
is_off() { [[ "$(out main nmos_enabled)" == False ]]; }
wait_until 5 "the scheduled off" is_off
sleep 0.3
agrees main false
enable main true
api PUT /api/v1/outputs/main '{"format": "stereo"}' >/dev/null
agrees main true
pass "a scheduled off survives a format change"

# Off and on without a pause while the format changes: in the end all agree.
python3 - "$WEB" "$NMOS" "$(sender main)" <<'EOF2' || fail "NMOS and the mixer disagree after format changes"
import http.client, json, sys, threading, time
from urllib.parse import urlsplit
web, nmos = (http.client.HTTPConnection(urlsplit(a).netloc) for a in sys.argv[1:3])
base = f"/x-nmos/connection/v1.2/single/senders/{sys.argv[3]}"
def req(c, method, path, body=None):
    c.request(method, path, body=json.dumps(body) if body else None, headers={"content-type": "application/json"})
    r = c.getresponse()
    return r.status, json.loads(r.read())
bad, codes = 0, {}
def hammer(stop):
    c = http.client.HTTPConnection(urlsplit(sys.argv[2]).netloc)
    on = False
    while not stop.is_set():
        code, _ = req(c, "PATCH", base + "/staged", {"master_enable": on, "activation": {"mode": "activate_immediate"}})
        codes[code] = codes.get(code, 0) + 1
        on = not on
for i in range(120):
    stop = threading.Event()
    t = threading.Thread(target=hammer, args=(stop,))
    t.start()
    time.sleep(0.01)
    req(web, "PUT", "/api/v1/outputs/main", {"format": "stereo" if i % 2 else "5.1"})
    stop.set()
    t.join()
    o = next(o for o in req(web, "GET", "/api/v1/status")[1]["outputs"] if o["signal"] == "main")
    want = (o["nmos_enabled"], o["mxl_flow_id"])
    for view in ("active", "staged"):
        d = req(nmos, "GET", f"{base}/{view}")[1]
        got = (d["master_enable"], d["transport_params"][0]["mxl_flow_id"])
        if got != want:
            bad += 1
            print(i, view, got, want)
print("disagree:", bad, "codes:", codes)
sys.exit(bad != 0 or set(codes) != {200})
EOF2
enable main true
agrees main true
pass "120 format changes under constant off and on: every PATCH taken, NMOS and the mixer agree"

# Killed while on, off at the next start (as after a downgrade): the old flow goes.
# With its MediaMTX, which keeps its ports else.
mapfile -t children < <(pgrep -P "$MIXER_PID")
kill -KILL "$MIXER_PID" "${children[@]}"
wait "$MIXER_PID" 2>/dev/null || true
[[ -e "$OWN/$MAIN.mxl-flow" ]] || fail "no flow left by the killed mixer"
state=$(find "$WORK" -name outputs.json)
python3 - "$state" <<'EOF2'
import json, sys
d = json.load(open(sys.argv[1]))
d["main"]["enabled"] = False
json.dump(d, open(sys.argv[1], "w"))
EOF2
start_mixer "${SETTINGS[@]}"
wait_until 10 "readiness" http_ok "$WEB/readyz"
agrees main false
agrees aux true
pass "the flow a killed mixer left is removed when its output is off"

# Unpublished while off, then published again: a new output is on.
enable main false
api DELETE /api/v1/outputs/main >/dev/null
api PUT /api/v1/outputs/main >/dev/null
agrees main true
pass "an output published again is on"
pass senders
