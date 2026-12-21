@echo off
rem Build KeylaPlus (Rust, release) and put the exe into the working copy that the user runs.
rem Settings (KeylaPlus.ini, Exceptions.txt) live there and are never touched.
rem Cargo: the portable one in D:\Programs\Programming\Rust\cargo
set PATH=D:\Programs\Programming\Rust\cargo\bin;%PATH%
set DEST=D:\Programs\Utility\KeylaPlus
pushd "%~dp0"
cargo build --release
if errorlevel 1 (echo BUILD FAILED & popd & pause & exit /b 1)
if not exist "%DEST%" mkdir "%DEST%"
copy /y "target\release\KeylaPlus.exe" "%DEST%\KeylaPlus.exe" >nul
if errorlevel 1 (echo Could not copy to %DEST%: exit the running KeylaPlus first ^(tray - Exit^) and run build.cmd again & popd & pause & exit /b 1)
popd
echo OK: %DEST%\KeylaPlus.exe
