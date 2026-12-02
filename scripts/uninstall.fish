#!/usr/bin/env fish
# Fish twin of scripts/uninstall.sh. Same behaviour.
set -lx HBOARD_INSTALL_SHELL fish
set dir (dirname (status filename))
exec bash "$dir/uninstall.sh" $argv
