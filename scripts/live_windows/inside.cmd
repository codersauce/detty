@echo off
rem Runs in the terminal that is tested: inside.cmd NAME FOLDER DETTY
rem Writes what detty says to FOLDER\NAME.json and .txt, and some variables.
set | findstr /b /i "TERM COLORTERM WT_ SSH_TTY MSYS" > "%~2\%~1.around.txt"
"%~3" --json > "%~2\%~1.json" 2> "%~2\%~1.errors.txt"
"%~3" > "%~2\%~1.txt" 2>> "%~2\%~1.errors.txt"
type nul > "%~2\%~1.done"
