# 更新记录

## v1.1 — 2026-12-27

### 新增

- **限时自动停止**开关：可设置 1–720 小时，或 1–43200 分钟（最长 30 天）。
- 支持 `− / +` 步进、直接输入数字，以及在「小时 / 分钟」之间切换单位。
- 运行中实时显示「还剩 HH:MM:SS」；到点自动停止定时截图并提示本次保存张数，窗口在托盘时发送托盘通知。
- 新增配置项：`auto_stop_enabled`、`auto_stop_value`、`auto_stop_unit`（保存在 `%APPDATA%\ChronoShot\ChronoShot.ini`）。
- 配置目录改为 `%APPDATA%\ChronoShot\ChronoShot.ini`（不再使用旧的 `%APPDATA%\SnapTimer` 目录）。

### 首个公开版本

- 英文名 **ChronoShot**（原暂定名 SnapTimer，GitHub 仓库同名）。
- README 提供简体中文 / English 双语版本（默认中文）。
- 按秒 / 分钟定时截图，开始即截、立即截一张、系统托盘、最近截图卡片、悬停提示、配置持久化等基础功能。
- 纯 Rust + Win32 原生实现，Direct2D 自绘界面，无运行库依赖。
