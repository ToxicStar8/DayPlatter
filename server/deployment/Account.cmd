@echo off
chcp 65001 >nul
python -X utf8 "%~dp0client.py" menu
if errorlevel 1 pause
