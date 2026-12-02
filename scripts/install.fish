#!/usr/bin/env fish
# Fish twin of scripts/install.sh. Same behaviour; enroll lines name fish.
set -lx HBOARD_INSTALL_SHELL fish
set dir (dirname (status filename))
exec bash "$dir/install.sh" $argv
