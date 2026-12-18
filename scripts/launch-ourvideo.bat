@echo off
setlocal
cd /d "%~dp0"
set "OURVIDEO_ROOT=%CD%"
set "OURVIDEO_CACHE_DIR=%CD%\_cache"
set "OURVIDEO_OFX_PATH=%CD%\ofx"
set "OURVIDEO_MEDIA_ROOTS=%CD%"
set "OURVIDEO_TOKEN_DIR=%OURVIDEO_CACHE_DIR%\control"
start "" "%CD%\ourvideo.exe" %*
