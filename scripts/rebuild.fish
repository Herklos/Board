#!/usr/bin/env fish
exec bash (dirname (status filename))/rebuild.sh $argv
