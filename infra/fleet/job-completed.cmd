@echo off
set PYTHONPATH=
set PYTHONHOME=
set PYTHONSTARTUP=
set PYTHONUSERBASE=
"E:\KhorBuild\volume\tools\python\python.exe" -I -S "%~dp0gate.py" complete
exit /b %ERRORLEVEL%
