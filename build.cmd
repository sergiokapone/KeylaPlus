@echo off
rem Build KeylaPlus.exe with the stock .NET Framework compiler (nothing to install)
"%windir%\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /out:"%~dp0KeylaPlus.exe" /r:System.Windows.Forms.dll /r:System.Drawing.dll "%~dp0KeylaPlus.cs"
if errorlevel 1 (echo BUILD FAILED & pause) else echo OK
