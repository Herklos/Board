#!/usr/bin/env fish
# Fish twin of scripts/release.sh. Same behaviour.
set dir (dirname (status filename))
exec bash "$dir/release.sh" $argv
