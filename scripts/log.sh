#!/bin/sh
. "$(dirname "$0")/instance.sh"
exec tail -n "${1:-50}" -f "$LOG_FILE"
