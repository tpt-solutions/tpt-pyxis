@echo off
rem Copyright (c) 2026 TPT Solutions
rem SPDX-License-Identifier: MIT OR Apache-2.0
rem
rem Builds the bridge as a Windows DLL for the host JVM check (tpt.pyxis.PyxisHostCheck).
rem Needs: Visual Studio Build Tools with the C++ workload (cl.exe), JAVA_HOME pointing at a JDK,
rem        and the Rust shim built for x86_64-pc-windows-msvc first:
rem        cargo build --release --target x86_64-pc-windows-msvc   (in mobile\android\rust)
rem Output: mobile\android\build\host\pyxis_jni.dll

setlocal
set "HERE=%~dp0.."
if "%JAVA_HOME%"=="" (
  echo JAVA_HOME is not set 1>&2
  exit /b 2
)
set "VCVARS=%ProgramFiles(x86)%\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if not exist "%VCVARS%" (
  echo vcvars64.bat not found at "%VCVARS%" 1>&2
  exit /b 2
)
call "%VCVARS%" >nul

set "SHIM=%HERE%\rust\target\x86_64-pc-windows-msvc\release\pyxis_android.lib"
if not exist "%SHIM%" (
  echo missing %SHIM%; build the rust shim for x86_64-pc-windows-msvc first 1>&2
  exit /b 2
)

if not exist "%HERE%\build\host" mkdir "%HERE%\build\host"
pushd "%HERE%"
cl /nologo /LD /W3 /WX /I "%JAVA_HOME%\include" /I "%JAVA_HOME%\include\win32" /I ..\include native\pyxis_jni.c ^
  /Fe:build\host\pyxis_jni.dll /Fo:build\host\ ^
  /link "%SHIM%" ws2_32.lib userenv.lib advapi32.lib ntdll.lib bcrypt.lib kernel32.lib synchronization.lib
set "RESULT=%ERRORLEVEL%"
popd
if not "%RESULT%"=="0" exit /b %RESULT%
echo built %HERE%\build\host\pyxis_jni.dll
