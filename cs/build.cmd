@echo off
rem Build KeylaPlus.exe with the stock .NET Framework compiler (nothing to install)
set FW=%windir%\Microsoft.NET\Framework64\v4.0.30319
"%FW%\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /win32icon:"%~dp0..\KeylaPlus.ico" /out:"%~dp0KeylaPlus.exe" /r:System.Windows.Forms.dll /r:System.Drawing.dll /lib:"%FW%\WPF" /r:UIAutomationClient.dll /r:UIAutomationTypes.dll /r:WindowsBase.dll "%~dp0KeylaPlus.cs"
if errorlevel 1 (echo BUILD FAILED & pause) else echo OK
