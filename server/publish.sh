#!/usr/bin/env bash
# Publish exactly the checked-out release, independently of the desktop installer.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
home="$HOME/.local/share/soundkeep-host"
config="$HOME/.config/soundkeep"
if [[ -f "$config/node-bin" ]]; then
    export PATH="$(cat "$config/node-bin"):$PATH"
fi
node -e 'if (+process.versions.node.split(".")[0]<24) throw Error("Soundkeep requires Node 24 or newer")'
mkdir -p "$home"
exec 9>"$home/build.lock"
flock 9
version=$(awk -F'"' '/^version = "/ {print $2;exit}' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] && grep -Fq "## [$version] -" CHANGELOG.md || {
    echo "Release version and changelog must match." >&2
    exit 1
}
prior=$(readlink "$home/current" || :)
stage=$(mktemp -d "$home/release.XXXXXXXX")
# Only remove disposable build directories created under this host directory.
cleanup() {
    if [[ "$(readlink "$home/current" || :)" != "$stage" ]]; then
        rm -rf -- "$stage"
    fi
}
trap cleanup EXIT
mkdir -p "$stage/src/theme"
cp -R web assets server test tsconfig.json package*.json Cargo.toml "$stage/"
cp src/theme/palettes.rs "$stage/src/theme/"
cd "$stage"
if [[ -n "$prior" ]] && cmp -s package-lock.json "$prior/package-lock.json" && cmp -s package.json "$prior/package.json"; then
    cp -a --reflink=auto "$prior/node_modules" .
else
    npm ci --ignore-scripts --no-audit --no-fund --prefer-offline
fi
npm run build
npm test
if [[ -n "$prior" ]] && cmp -s dist/current.json "$prior/dist/current.json" && diff -qr server "$prior/server" >/dev/null && cmp -s package-lock.json "$prior/package-lock.json"; then
    echo "Soundkeep is already current."
    exit 0
fi
switch_to() {
    ln -s "$1" "$home/next-$$"
    mv -Tf "$home/next-$$" "$home/current"
}
switch_to "$stage"
if systemctl --user restart soundkeep.service && node --env-file="$config/server.env" --input-type=module <<'HEALTH'
import {readFile} from 'node:fs/promises'
import {setTimeout} from 'node:timers/promises'
import {get} from 'node:http'
const expected=JSON.parse(await readFile('dist/current.json')).id
const host=new URL(process.env.SOUNDKEEP_ORIGIN).host
function check(){
    return new Promise(resolve=>{
        const req=get('http://127.0.0.1:8788/api/v1/health',{headers:{Host:host,'Tailscale-User-Login':process.env.SOUNDKEEP_OWNER}},res=>{
            let raw=''
            res.on('data',c=>raw+=c)
            res.on('end',()=>{try{resolve(res.statusCode===200&&JSON.parse(raw).id===expected)}catch{resolve(false)}})
        })
        req.setTimeout(2000,()=>req.destroy())
        req.on('error',()=>resolve(false))
    })
}
for(let i=0;i<30;i++){if(await check())process.exit(0);await setTimeout(500)}
process.exit(1)
HEALTH
then
    echo "Soundkeep $version is running."
    older=$(readlink "$home/previous" || :)
    if [[ -n "$prior" ]]; then
        ln -sfn "$prior" "$home/previous"
        if [[ "$older" == "$home"/release.* && "$older" != "$prior" && "$older" != "$stage" && "$(dirname "$older")" == "$home" ]]; then
            rm -rf -- "$older"
        fi
    fi
else
    echo "Soundkeep failed its health check." >&2
    if [[ -n "$prior" ]]; then
        switch_to "$prior"
        systemctl --user restart soundkeep.service
    else
        systemctl --user stop soundkeep.service
        unlink "$home/current"
    fi
    exit 1
fi
