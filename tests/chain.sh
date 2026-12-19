#!/bin/bash
rig=${HOLLOW_RIG:-$HOME/.cache/hollow-regtest}
exec unshare -rn bash -c '
rig=$1; shift
ip link set lo up
data=$(mktemp -d "$rig/data.XXXX")
"$rig/monero/monerod" --regtest --offline --fixed-difficulty 1 --data-dir "$data" --rpc-bind-ip 127.0.0.1 --rpc-bind-port 28081 --no-igd --no-zmq --hide-my-port --disable-dns-checkpoints --check-updates disabled --non-interactive --log-level 0 > "$rig/monerod.log" 2>&1 &
pid=$!
for i in $(seq 60); do
    curl -s http://127.0.0.1:28081/get_info > /dev/null && break
    sleep 0.5
done
"$@"; code=$?
kill $pid; wait $pid 2>/dev/null
exit $code' _ "$rig" "$@"
