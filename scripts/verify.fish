#!/usr/bin/env fish
# Use the same verification checks from either shell.
exec bash (dirname (status filename))/verify.sh $argv
