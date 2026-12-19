#!/bin/bash
set -e
old=$1 new=$2 home=$3
"$old" "$home" | grep -E 'ALL CHECKS|reopen'
"$new" compat "$home"
