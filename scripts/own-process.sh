# A process a script started in an earlier call, told again from any other. A number alone is not enough: after a
# crash or a reboot it is somebody else's. So the script keeps `started_at PID` beside the number, and looks or
# signals only while `still_ours PID STARTED` holds. Sourced by instance.sh; scripts/test_own_process.py checks it.

# When this process began: one word, or nothing when it has ended.
started_at() {
  case "$1" in ""|*[!0-9]*) return 0 ;; esac
  if [ -r /proc/self/stat ]; then
    # The name can hold spaces and brackets, so count from behind its last one: 1 is the state, 20 the start.
    set -- "$(sed 's/.*) //' "/proc/$1/stat" 2>/dev/null | awk '$1 != "Z" && $1 != "X" { print $20 }')"
    # Counted from the boot, so a number alone would fit a process of another one.
    [ -z "$1" ] || echo "$1@$(cat /proc/sys/kernel/random/boot_id)"
  else
    LC_ALL=C ps -o lstart= -p "$1" 2>/dev/null | tr -s ' ' '_'
  fi
}

# No when it has ended, or the number is another's now.
still_ours() {
  set -- "$(started_at "$1")" "${2:-}"
  [ -n "$1" ] && [ "$1" = "$2" ]
}

# end_ours SIGNAL PID STARTED: signals it if it is ours and waits for it to end. Fails, and says so, when it still
# runs: whoever calls keeps its record then.
end_ours() {
  still_ours "$2" "${3:-}" || return 0
  kill "-$1" "$2" 2>/dev/null || true
  for _ in $(seq 100); do
    still_ours "$2" "$3" || return 0
    sleep 0.1
  done
  echo "process $2 still runs, 10 s after it was told to end" >&2
  return 1
}
