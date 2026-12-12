#!/usr/bin/env bash
# Match test: an app's real window against its off-screen picture, pixel for pixel.
#
#   scripts/match-real-window.sh [options] -- <app command...>
#
# The real half runs the app with its own screenshot hook: <VAR>=<png> and <VAR>_SIZE=<w>x<h>,
# and <VAR>_CLICKS=<clicks> when clicks are given. The app saves one frame and quits.
# The off-screen half runs the same command with EGUI_HEADLESS=1 at the same size and scale,
# clicks the same points, and saves a picture through `ui_screenshot`. Then the two pictures
# are diffed. Exit 0 when every pixel matches, 1 when any differs, 2 when a half failed.
#
# Options:
#   --shot-env VAR    the app's screenshot hook, like MY_APP_SCREENSHOT (needed for the real half)
#   --size WxH        window size in screen points (default 1280x780)
#   --clicks "x,y;x,y"  points to click, in points, before the picture
#   --theme light|dark  the look the off-screen half reports as the system's (default: the app's own)
#   --scale N         points to pixels off screen (default: read from the real picture, else 1)
#   --out DIR         where pictures and logs go (default: a fresh temporary folder)
#   --offscreen-only  skip the real window: take the off-screen picture alone
#
# Environment set before the script reaches both halves, so app settings go there.
set -euo pipefail

usage() { sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }

shot_env="" size="1280x780" clicks="" theme="" scale="" out="" offscreen_only=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --shot-env) shot_env="$2"; shift 2 ;;
    --size) size="$2"; shift 2 ;;
    --clicks) clicks="$2"; shift 2 ;;
    --theme) theme="$2"; shift 2 ;;
    --scale) scale="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --offscreen-only) offscreen_only=1; shift ;;
    --) shift; break ;;
    -h|--help) usage ;;
    *) echo "unknown option: $1" >&2; usage ;;
  esac
done
[[ $# -gt 0 ]] || { echo "no app command after --" >&2; usage; }
[[ "$size" =~ ^[0-9]+x[0-9]+$ ]] || { echo "--size wants WxH, got $size" >&2; exit 2; }
if [[ $offscreen_only == 0 && -z "$shot_env" ]]; then
  echo "the real half needs --shot-env, or pass --offscreen-only" >&2
  exit 2
fi

repo="$(cd "$(dirname "$0")/.." && pwd)"
out="${out:-$(mktemp -d "${TMPDIR:-/tmp}/match-real-window.XXXXXX")}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
width="${size%x*}"

cargo build -q --manifest-path "$repo/Cargo.toml" -p egui-headless --example match_window
tool="$(cargo build -q --manifest-path "$repo/Cargo.toml" -p egui-headless --example match_window \
  --message-format=json | sed -n 's/.*"executable":"\([^"]*match_window\)".*/\1/p' | tail -1)"
[[ -x "$tool" ]] || { echo "could not find the match_window tool" >&2; exit 2; }

# Waits up to $2 seconds for pid $1 to end; stops it by its pid if it is still running.
wait_or_stop() {
  local pid="$1" secs="$2" i
  for ((i = 0; i < secs * 10; i++)); do
    kill -0 "$pid" 2>/dev/null || { wait "$pid" 2>/dev/null || true; return 0; }
    sleep 0.1
  done
  echo "pid $pid still running after ${secs}s; stopping it" >&2
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  return 1
}

# The real window: the app's own hook saves one frame and quits.
if [[ $offscreen_only == 0 ]]; then
  echo "real window: $out/real.png"
  hook=("$shot_env=$out/real.png" "${shot_env}_SIZE=$size")
  [[ -n "$clicks" ]] && hook+=("${shot_env}_CLICKS=$clicks")
  env "${hook[@]}" "$@" >"$out/real.log" 2>&1 &
  wait_or_stop $! 300 || { echo "the real window never quit; see $out/real.log" >&2; exit 2; }
  [[ -s "$out/real.png" ]] || { echo "the hook saved no picture; see $out/real.log" >&2; exit 2; }
  if [[ -z "$scale" ]]; then
    read -r real_w _ < <("$tool" size "$out/real.png")
    scale="$(awk -v px="$real_w" -v pt="$width" 'BEGIN { print px / pt }')"
  fi
fi
scale="${scale:-1}"

# Off screen: same command, same size and scale; stdin stays open until the picture is saved.
echo "off screen at ${size} points, scale $scale: $out/offscreen.png"
rm -f "$out/ready.json" "$out/stdin"
mkfifo "$out/stdin"
look=()
[[ -n "$theme" ]] && look=("EGUI_HEADLESS_THEME=$theme")
env EGUI_HEADLESS=1 EGUI_HEADLESS_SIZE="$size" EGUI_HEADLESS_PIXELS_PER_POINT="$scale" \
  EGUI_HEADLESS_READY="$out/ready.json" ${look[@]+"${look[@]}"} "$@" \
  <"$out/stdin" >"$out/offscreen.log" 2>&1 &
app=$!
exec 3>"$out/stdin"
for ((i = 0; i < 1800; i++)); do
  [[ -s "$out/ready.json" ]] && break
  kill -0 "$app" 2>/dev/null || { echo "the app ended before it was ready; see $out/offscreen.log" >&2; exit 2; }
  sleep 0.1
done
[[ -s "$out/ready.json" ]] || { exec 3>&-; wait_or_stop "$app" 10 || true; echo "no ready file after 180 s" >&2; exit 2; }
shot_ok=0
"$tool" shoot "$out/ready.json" "$out/offscreen.png" "$clicks" || shot_ok=$?
exec 3>&-
wait_or_stop "$app" 10 || true
[[ $shot_ok == 0 && -s "$out/offscreen.png" ]] || { echo "no off-screen picture; see $out/offscreen.log" >&2; exit 2; }

if [[ $offscreen_only == 1 ]]; then
  "$tool" size "$out/offscreen.png" | awk '{ print "off-screen picture: " $1 "x" $2 " pixels" }'
  exit 0
fi
"$tool" diff "$out/real.png" "$out/offscreen.png" "$out/diff.png"
