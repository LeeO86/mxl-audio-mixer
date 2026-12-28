#!/usr/bin/env bash
# A source flow that pauses, disappears or is replaced under the same flow id: the
# input must notice it, open the flow again by itself, and the output must be right
# again within 3 s. Also an IS-05 activation with unchanged parameters, and
# master_enable false -> true.
# shellcheck source=tests/integration/lib.sh
source "$(dirname "$0")/lib.sh"

FLOW=45454545-4545-4454-8545-454545454545
DOMAIN=56565656-5656-4565-8656-565656565656
TONES="$WORK/mxl/tones"
writer() { # [domain dir] [channels]
    start_tone "${1:-$TONES}" "$FLOW" --domain-id "$DOMAIN" --channels "${2:-2}"
}
killed() { # the writer dies: its files stay
    kill -KILL "$TONE_PID"
    wait "$TONE_PID" 2>/dev/null || true
}
stopped() { # a clean end: its flow is deleted
    kill -TERM "$TONE_PID"
    wait "$TONE_PID" || true
}

writer
wait_until 10 "tone flow" test -d "$TONES/$FLOW.mxl-flow"
start_mixer NMOS_SEED=it-replaced
OWN=$(json "$WEB/api/v1/status" "d['mxl']['output_domain_dir']")
api PATCH /api/v1/inputs/1 '{"extra_delay": 20}' >/dev/null
route 1 "$DOMAIN" "$FLOW"
wait_until 5 "input 1 running" is_state 1 running
api POST /api/v1/strips '{"id": "vox", "name": "Vox", "format": "mono", "patch": [{"input": 1, "channel": 1}]}' >/dev/null
api POST /api/v1/buses '{"id": "main", "name": "Main", "format": "stereo"}' >/dev/null
api PUT /api/v1/sends/vox/main >/dev/null
OUT_FLOW=$(api PUT /api/v1/outputs/main | python3 -c "import json, sys; print(json.load(sys.stdin)['mxl_flow_id'])")
sleep 0.5
probe 1 1:1:0.70710677
PID=$MIXER_PID

REOPENS=0
back() { # <what> [reopened]: running within 3 s of now, then the output is sample-exact again
    local start=${EPOCHREALTIME/./} ms
    wait_until 3 "input 1 running again: $1" is_state 1 running
    ms=$(((${EPOCHREALTIME/./} - start) / 1000))
    sleep 0.3
    probe 1 1:1:0.70710677
    kill -0 "$PID" || fail "the mixer ended: $1"
    # "running" alone could be the old reader: a replaced flow must have been opened again.
    if [[ "${2:-}" == reopened ]]; then
        (($(input 1 reopens) > REOPENS)) || fail "not opened again: $1"
    fi
    REOPENS=$(input 1 reopens)
    pass "$1: running after $ms ms, the output is right (reopens $(input 1 reopens), missing samples $(input 1 missing_samples))"
}

missing=$(input 1 missing_samples)
kill -STOP "$TONE_PID"
sleep 5
[[ "$(input 1 state)" == stalled ]] || fail "input 1 is $(input 1 state), not stalled, while the writer pauses"
kill -CONT "$TONE_PID"
back "the writer paused for 5 s"
(($(input 1 missing_samples) > missing)) || fail "the pause was not counted"

stopped
sleep 5
[[ "$(input 1 state)" == waiting ]] || fail "input 1 is $(input 1 state), not waiting, without the flow"
writer
back "the flow deleted, back after 5 s" reopened

stopped
sleep 12
writer
back "the flow deleted, back after 12 s" reopened

for channels in 8 1 2; do
    stopped
    writer "$TONES" "$channels"
    sleep 0.3
    back "the flow replaced at once, now $channels channels" reopened
    [[ "$(input 1 channels)" == "$channels" ]] || fail "input 1 shows $(input 1 channels) channels, not $channels"
done

stopped
writer
sleep 0.3
back "the flow replaced at once" reopened

killed
sleep 5
writer
sleep 0.3
back "the writer killed, a new one on the files it left" reopened

killed
mv "$TONES" "$WORK/gone"
sleep 5
[[ "$(input 1 state)" == waiting ]] || fail "input 1 is $(input 1 state), not waiting, without the domain"
writer
back "the whole domain gone, back after 5 s" reopened

# A mirror that is replaced: a complete flow directory is renamed into place.
killed
writer "$WORK/stage"
wait_until 10 "the staged flow" test -d "$WORK/stage/$FLOW.mxl-flow"
sleep 0.3
mv "$TONES/$FLOW.mxl-flow" "$WORK/old-flow"
mv "$WORK/stage/$FLOW.mxl-flow" "$TONES/$FLOW.mxl-flow"
sleep 0.3
back "the flow replaced by rename" reopened
if grep -q "$FLOW.*(deleted)" "/proc/$PID/maps"; then fail "a deleted flow is still mapped"; fi

route 1 "$DOMAIN" "$FLOW"
back "an IS-05 activation with unchanged parameters"
route 1 "$DOMAIN" "$FLOW" false
wait_until 3 "input 1 unrouted" is_state 1 unrouted
route 1 "$DOMAIN" "$FLOW"
back "master_enable false, then true"

# Another domain whose directory name is the start of the present one's, with the same flow id.
TEN=57575757-5757-4575-8757-575757575757
ONE=58585858-5858-4585-8858-585858585858
start_tone "$WORK/mxl/cam10" "$FLOW" --domain-id "$TEN" --channels 2
start_tone "$WORK/mxl/cam1" "$FLOW" --domain-id "$ONE" --channels 2
wait_until 10 "the flows of cam10 and cam1" test -d "$WORK/mxl/cam10/$FLOW.mxl-flow" -a -d "$WORK/mxl/cam1/$FLOW.mxl-flow"
reads() { # <domain directory> <other directory>: the input is mapped from the first only
    grep -q "/$1/$FLOW" "/proc/$PID/maps" && ! grep -q "/$2/$FLOW" "/proc/$PID/maps"
}
route 1 "$TEN" "$FLOW"
wait_until 3 "input 1 on cam10" reads cam10 cam1
route 1 "$ONE" "$FLOW"
wait_until 3 "input 1 on cam1" reads cam1 cam10
back "a new route from cam10 to cam1"

# Two directories with one domain id (an origin and its mirror): the flow is dead in
# one (its writer killed, the files left) and live in the other, in both directions.
TWIN=59595959-5959-4595-8959-595959595959
twin() { start_tone "$WORK/mxl/$1" "$FLOW" --domain-id "$TWIN" --channels 2; }
twin origin
wait_until 10 "the flow of origin" test -d "$WORK/mxl/origin/$FLOW.mxl-flow"
route 1 "$TWIN" "$FLOW"
wait_until 3 "input 1 on origin" reads origin twin-mirror
killed
twin twin-mirror
wait_until 3 "input 1 on the live flow of the mirror" reads twin-mirror origin
back "the origin is dead, the flow lives in the mirror (same domain id)" reopened
killed
twin origin
wait_until 3 "input 1 on the live flow of the origin" reads origin twin-mirror
back "the mirror is dead, the flow lives in the origin (same domain id)" reopened
# Dead in both: no swapping back and forth. 12 s, so the slower search is used too.
killed
for _ in $(seq 24); do
    sleep 0.5
    reads origin twin-mirror || fail "input 1 left the origin for the dead flow of the mirror"
done
twin twin-mirror
wait_until 4 "input 1 on the live flow of the mirror again" reads twin-mirror origin
back "dead in both, then back in the mirror" reopened
pass replaced
