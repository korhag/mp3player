#!/usr/bin/env bash
# Run as the desktop owner's unprivileged account on the Linux server.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
if ! command -v node >/dev/null; then
    for bin in "$HOME"/projects/.runtime/node-v*/bin; do
        if [[ -x "$bin/node" ]]; then export PATH="$bin:$PATH"; fi
    done
fi
node -e 'if (+process.versions.node.split(".")[0]<24) throw Error("Soundkeep requires Node 24 or newer")'
node_path=$(command -v node)
config="$HOME/.config/soundkeep"
units="$HOME/.config/systemd/user"
mkdir -p "$config" "$units" "$HOME/Music/Soundkeep" "$HOME/.local/share/soundkeep-server"
printf '%s\n' "$(dirname "$node_path")" >"$config/node-bin"
existing=$(git config --get core.hooksPath || :)
if [[ -n "$existing" && "$existing" != .githooks ]] || [[ -z "$existing" && -e .git/hooks/post-merge ]]; then
    echo "A Git hook is already configured. Integrate .githooks/post-merge with that hook first." >&2
    exit 1
fi
if [[ ! -s "$config/server.env" ]]; then
    tailscale status --json | node --input-type=module -e '
        import {readFileSync} from "node:fs"
        const s=JSON.parse(readFileSync(0)),me=s.Self,owner=s.User[me.UserID]?.LoginName
        if(!owner||me.Tags?.length||s.BackendState!=="Running")throw Error("A signed-in Tailscale user is required")
        console.log("SOUNDKEEP_OWNER="+owner)
        console.log("SOUNDKEEP_ORIGIN=https://"+me.DNSName.replace(/\.$/,"")+":8443")
        console.log("PORT=8788")
    ' >"$config/server.env.new"
    mv "$config/server.env.new" "$config/server.env"
fi
route=$(tailscale serve status --json | node --input-type=module -e '
    import {readFileSync} from "node:fs"
    const status=JSON.parse(readFileSync(0))
    const present=Object.entries(status.Web||{}).some(([host,value])=>host.endsWith(":8443")&&value.Handlers?.["/"]?.Proxy==="http://127.0.0.1:8788")
    if(status.TCP?.["8443"]&&!present){
        throw Error("Tailscale port 8443 is already in use by another service")
    }
    if(Object.entries(status.AllowFunnel||{}).some(([host,enabled])=>host.endsWith(":8443")&&enabled))throw Error("Choose a private Tailscale port. Funnel is enabled on 8443.")
    console.log(present?"ready":"missing")
')
cat >"$units/soundkeep.service" <<UNIT
[Unit]
Description=Soundkeep private music library and iPhone app
[Service]
WorkingDirectory=%h/.local/share/soundkeep-host/current
EnvironmentFile=%h/.config/soundkeep/server.env
ExecStart="$node_path" server/server.mjs
Restart=on-failure
RestartSec=5
UMask=0077
NoNewPrivileges=yes
[Install]
WantedBy=default.target
UNIT
systemctl --user daemon-reload
systemctl --user enable soundkeep.service
bash server/publish.sh
systemctl --user start soundkeep.service
git config --local core.hooksPath .githooks
if [[ "$route" != ready ]] && ! tailscale serve --bg --https=8443 http://127.0.0.1:8788; then
    echo "Soundkeep is running locally. If Tailscale denied access, run this in an administrator terminal." >&2
    echo "sudo tailscale serve --bg --https=8443 http://127.0.0.1:8788" >&2
    exit 1
fi
node --env-file="$config/server.env" -e 'console.log("Open in Safari  "+process.env.SOUNDKEEP_ORIGIN+"/")'
