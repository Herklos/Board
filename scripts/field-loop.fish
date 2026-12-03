#!/usr/bin/env fish
# Use the same field-loop questions from fish. See scripts/field-loop.sh.
exec bash (dirname (status filename))/field-loop.sh $argv
