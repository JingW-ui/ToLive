@echo off
cd /d "%~dp0"

rem ToLive 启动器,双击即启动 release 构建,未构建时给出提示
set EXE=target\release\tolive-app.exe

if not exist "%EXE%" (
    echo [ToLive] 未找到 %EXE%
    echo 请先在项目根目录执行: npm run tauri build
    echo 或: cargo build --release --features tauri/custom-protocol
    echo ^(裸 cargo build --release 不带 custom-protocol,exe 会按开发模式连 localhost:5173 显示拒绝连接^)
    pause
    exit /b 1
)

start "" "%EXE%"
