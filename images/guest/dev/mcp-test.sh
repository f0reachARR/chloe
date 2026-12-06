#!/usr/bin/env bash
# The MCP server for chat AIs (stage 29), against a real gateway and workspace VM: an MCP client
# registers, the user allows it on the consent page for one workspace, and the client runs a
# command, drives a persistent shell session (busy while a command runs, exit code from OSC 133),
# reads and writes files, publishes a port, and loses access when the user revokes it.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
state="$root/build/dev/mcp"
logs="$state/logs"
work="$(mktemp -d)"
prefix=chloe-mcp-
ssh_port=2231
keys_port=18907
api_port=18923
base="http://127.0.0.1:$api_port"

cleanup() {
    kill "${keys_pid:-}" "${gateway_pid:-}" 2>/dev/null || true
    docker ps -aq --filter "name=^$prefix" | xargs -r docker rm -f >/dev/null
    rm -rf "$work"
}
trap cleanup EXIT

# shellcheck source=gateway-lib.sh
source "$here/gateway-lib.sh"

docker ps -aq --filter "name=^$prefix" | xargs -r docker rm -f >/dev/null
rm -rf "$state"
mkdir -p "$logs" "$work/keys"
ssh-keygen -q -t ed25519 -N '' -C alice -f "$work/alice"
cp "$work/alice.pub" "$work/keys/alice.keys"
python3 -m http.server --bind 127.0.0.1 --directory "$work/keys" "$keys_port" >/dev/null 2>&1 &
keys_pid=$!

cat > "$work/gateway.toml" <<EOF
listen = "127.0.0.1:$ssh_port"
host_key = "$state/host_key"
github_url = "http://127.0.0.1:$keys_port"
database = "$state/chloe.db"
master_key = "$state/master.key"
allowed_users = ["alice"]

[api]
listen = "127.0.0.1:$api_port"
public_url = "$base"
proxy_url = "http://preview.localhost:$api_port"
mcp = true

[runner]
guest_dir = "$root/build/guest"
egress_bin = "$root/target/debug/chloe-egress"
state_root = "$state/workspaces"
name_prefix = "$prefix"
EOF

cargo build --quiet --manifest-path "$root/Cargo.toml" -p chloe-gateway -p chloe-egress
docker build -q -t chloe-dev-runner -f "$here/runner.Dockerfile" "$here/.." >/dev/null
"$root/target/debug/chloe-gateway" --config "$work/gateway.toml" > "$logs/gateway.log" 2>&1 &
gateway_pid=$!
wait_until 10 bash -c "exec 3<>/dev/tcp/127.0.0.1/$ssh_port"

ssh_opts=(-p "$ssh_port" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null
    -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes -o LogLevel=ERROR)
as() { local user="$1"; shift; ssh "${ssh_opts[@]}" -i "$work/alice" "$user@127.0.0.1" "$@"; }
json() { python3 -c "import json,sys; print(json.load(sys.stdin)$1)"; }
jar="$work/cookies"

section "sign in"
check workspace "created shell" as alice chloe ws create shell
link="$(as alice chloe web login | grep -o 'http://[^ ]*' | tail -1)"
code="${link##*code=}"
check web-session "204" curl -s -o /dev/null -w '%{http_code}' -c "$jar" -H "Origin: $base" \
    -H 'Content-Type: application/json' -d "{\"code\":\"$code\"}" "$base/api/auth/link"

section "oauth"
check unauthenticated "resource_metadata=\"$base/.well-known/oauth-protected-resource/mcp\"" \
    curl -s -D - -o /dev/null -X POST "$base/mcp"
check resource-metadata "\"authorization_servers\":[\"$base\"]" \
    curl -s "$base/.well-known/oauth-protected-resource/mcp"
check as-metadata "\"registration_endpoint\":\"$base/oauth/register\"" \
    curl -s "$base/.well-known/oauth-authorization-server"
client_id="$(curl -s -H 'Content-Type: application/json' -d '{
    "redirect_uris": ["http://127.0.0.1:9/callback"], "token_endpoint_auth_method": "none",
    "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"],
    "client_name": "mcp-test", "scope": "shell"}' "$base/oauth/register" | json "['client_id']")"
present() { [ -n "$1" ] && echo present; }
check registered "present" present "$client_id"
verifier="$(python3 -c 'import secrets; print(secrets.token_urlsafe(48))')"
challenge="$(python3 -c "import base64,hashlib,sys; print(base64.urlsafe_b64encode(hashlib.sha256(sys.argv[1].encode()).digest()).rstrip(b'=').decode())" "$verifier")"
query="response_type=code&client_id=$client_id&redirect_uri=http%3A%2F%2F127.0.0.1%3A9%2Fcallback&scope=shell&state=st1&code_challenge=$challenge&code_challenge_method=S256&resource=http%3A%2F%2F127.0.0.1%3A$api_port%2Fmcp"
# Without a session, the authorization request sends the user to sign in first.
check sign-in-first "location: /login" curl -s -D - -o /dev/null "$base/oauth/authorize?$query"
# Signed in, it goes on to the web UI's consent page with the same request.
check consent-page-redirect "location: /connect?$query" curl -s -D - -o /dev/null -b "$jar" "$base/oauth/authorize?$query"
request="$(python3 -c 'import sys, urllib.parse; print(urllib.parse.quote(sys.argv[1], safe=""))' "$query")"
curl -s -b "$jar" "$base/api/v1/mcp-consent?request=$request" > "$work/consent.json"
check consent-info '"client_name":"mcp-test"' cat "$work/consent.json"
workspace_id="$(python3 -c 'import json,sys; print(next(w["id"] for w in json.load(open(sys.argv[1]))["workspaces"] if w["name"] == "shell"))' "$work/consent.json")"
location="$(curl -s -b "$jar" -H "Origin: $base" -H 'Content-Type: application/json' \
    -d "$(python3 -c 'import json,sys; print(json.dumps({"request": sys.argv[1], "allow": True, "workspace_id": int(sys.argv[2])}))' "$query" "$workspace_id")" \
    "$base/api/v1/mcp-consent" | json "['redirect']")"
check consent-redirect "state=st1" echo "$location"
# An API token cannot answer for the user.
api_token="$(as alice chloe token create t | head -1)"
check consent-not-by-token "only from the web UI" curl -s -H "Authorization: Bearer $api_token" "$base/api/v1/mcp-consent?request=$request"
auth_code="$(echo "$location" | grep -o 'code=[^&]*' | cut -d= -f2)"
token="$(curl -s --data-urlencode grant_type=authorization_code --data-urlencode "code=$auth_code" \
    --data-urlencode "redirect_uri=http://127.0.0.1:9/callback" --data-urlencode "client_id=$client_id" \
    --data-urlencode "code_verifier=$verifier" --data-urlencode "resource=$base/mcp" \
    "$base/oauth/token" | json "['access_token']")"
check access-token "present" present "$token"
mcp() { python3 "$here/mcp-client.py" "$base/mcp" "$token" "$@"; }

section "tools"
check status-stopped "the VM is stopped" mcp status
# exec starts the VM and runs the command as a job.
check exec "exit code 3" mcp exec '{"command": "echo hello from $(hostname); exit 3"}'
check exec-output "hello from shell" mcp exec '{"command": "echo hello from $(hostname)"}'
check session-open "opened session t" mcp session_open '{"name": "t"}'
check session-idle "session t: idle" mcp session_wait '{"session": "t", "timeout_secs": 30}'
check session-send "typed" mcp session_send '{"session": "t", "text": "sleep 4; echo fin; false"}'
check session-running "running sleep" mcp status
busy() { curl -s -b "$jar" "$base/api/v1/workspaces?status=true" | grep -q 'mcp-session-t'; }
check session-busy "yes" bash -c "$(declare -f busy); jar=$jar base=$base; busy && echo yes"
check session-wait "last exit code 1" mcp session_wait '{"session": "t", "timeout_secs": 30}'
check session-output "fin" mcp session_read '{"session": "t", "lines": 20}'
check session-close "closed session t" mcp session_close '{"session": "t"}'
check sessions-gone "No sessions." mcp status
# Closing ends what ran in the session too, under runuser.
hold_session() {
    mcp session_open '{"name": "hold"}' >/dev/null
    mcp session_send '{"session": "hold", "text": "sleep 4242"}'
}
sleepers() { mcp exec '{"command": "pgrep -a -x sleep | grep -w 4242 || echo none left"}'; }
no_sleepers() { sleepers | grep -q 'none left'; }
check session-hold "typed" hold_session
wait_until 10 bash -c "$(declare -f mcp sleepers); here=$here base=$base token=$token; sleepers | grep -qw 4242" || true
check sleeper-running "sleep 4242" sleepers
check close-hold "closed session hold" mcp session_close '{"session": "hold"}'
wait_until 15 bash -c "$(declare -f mcp sleepers no_sleepers); here=$here base=$base token=$token; no_sleepers" || true
check close-ends-commands "none left" sleepers
check exec-timeout "stopped after the timeout" mcp exec '{"command": "sleep 60", "timeout_secs": 2}'

section "files and ports"
# A relative path is under /workspace; missing directories are made, and the file is the user's.
check file-write "wrote 14 bytes to notes/a.txt" mcp file_write '{"path": "notes/a.txt", "content": "one\ntwo\nthree\n"}'
check file-owner "user /workspace/notes/a.txt" mcp exec '{"command": "stat -c \"%U %n\" /workspace/notes/a.txt"}'
check file-read "lines 2-2; more lines follow, pass offset 3" mcp file_read '{"path": "/workspace/notes/a.txt", "offset": 2, "limit": 1}'
check file-missing "No such file" mcp file_read '{"path": "nope.txt"}'
check file-fifo "not a regular file" bash -c "$(declare -f mcp); here=$here base=$base token=$token; mcp exec '{\"command\": \"mkfifo /workspace/fifo\"}' >/dev/null; mcp file_read '{\"path\": \"fifo\"}'"
check file-byte-cap "more lines follow" bash -c "$(declare -f mcp); here=$here base=$base token=$token; mcp exec '{\"command\": \"seq 1 100000 > /workspace/big.txt\"}' >/dev/null; mcp file_read '{\"path\": \"big.txt\", \"limit\": 200000}'"
check port-publish "published port 5173 (http): http://" mcp port_publish '{"port": 5173}'
check port-list ".preview.localhost:$api_port/" mcp port_list
check port-unpublish "unpublished port 5173" mcp port_unpublish '{"port": 5173}'

section "tasks"
check ws-stop "stopped" as alice chloe ws stop shell
check stopped-no-start "the workspace VM is stopped" mcp session_read '{"session": "t"}'
check stays-stopped "the VM is stopped" mcp status
# A client with the tasks extension gets the call that starts the VM as a task.
check task-exec "task: completed" python3 "$here/mcp-client.py" --tasks "$base/mcp" "$token" exec '{"command": "echo task-ok"}'
check task-output "task-ok" python3 "$here/mcp-client.py" --tasks "$base/mcp" "$token" exec '{"command": "echo task-ok"}'

section "revoke"
grant="$(as alice chloe mcp list | cut -f1 | head -1)"
check grant-listed "mcp-test" as alice chloe mcp list
check revoke "revoked MCP access $grant" as alice chloe mcp revoke "$grant"
check revoked "HTTP 401" mcp status
tool_calls() { [ "$(strip_colors "$logs/gateway.log" | grep -c 'MCP tool call')" -ge 10 ] && echo yes; }
check audit "yes" tool_calls

timing_summary
