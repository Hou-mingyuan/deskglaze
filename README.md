<div align="center">

<img src="assets/banner.svg" alt="DeskGlaze 琉璃桌面" width="100%">

<br>

**可自由定制的 Windows 11 桌面外壳：用 Dock + 顶栏替代系统任务栏，外观随心调，功能可用插件扩展。**

*A customizable desktop shell for Windows 11: a Dock and top bar that replace the taskbar, with adjustable looks and plugin support.*

<br>

[![License](https://img.shields.io/github/license/perfree/deskglaze?style=for-the-badge&color=7a5cff)](LICENSE)
[![Stars](https://img.shields.io/github/stars/perfree/deskglaze?style=for-the-badge&logo=github&color=e0489b)](https://github.com/perfree/deskglaze/stargazers)
[![Last commit](https://img.shields.io/github/last-commit/perfree/deskglaze?style=for-the-badge&color=17a854)](https://github.com/perfree/deskglaze/commits/main)
<br>
![Windows 11](https://img.shields.io/badge/Windows_11-0078D4?style=for-the-badge)
![Rust](https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white)
![Win32](https://img.shields.io/badge/纯_Win32-0d6e84?style=for-the-badge)

### 🌏 **简体中文** ｜ [English](README.en.md)

[✨ 功能](#-功能) · [🚀 使用](#-使用) · [🧩 插件](#-插件) · [🎨 自定义](#-自定义) · [🗺️ 计划](#%EF%B8%8F-计划) · [🔨 构建](#-构建)

</div>

---

## 💎 亮点

| | |
| :---: | --- |
| 🪶 **轻巧** | Rust + 纯 Win32，单个 exe，约 1 MB，无需安装 |
| 🫧 **通透** | 液态玻璃、毛玻璃、透明、纯色，自带 9 套风格、12 种布局 |
| 🧩 **可扩展** | 一个 `plugin.ini` 就是一个插件，自带 10 个 |
| 🛟 **安全** | 不注入、不结束 Explorer，不修改 Shell 注册表；异常结束时自动恢复系统任务栏 |

## ✨ 功能

- 🚢 **Dock**：放大动画、运行指示、窗口预览、任务进度条与角标、最近文件（跳转列表）、右键菜单、拖拽排序、拖入固定、向上拖出移除、拖文件到图标打开、回收站；自动隐藏可选总是、窗口最大化或全屏时、被窗口挡住时
- 🎨 **风格**：4 种材质、9 套预设；浅色 / 深色 / 跟随系统 / 夜间自动；强调色可从壁纸自动取色；图标可变黑白、染色或淡雅；运行指示样式、边框、阴影、字体；三个槽位保存整套方案
- 💧 **真正的液态玻璃**（可选，默认关闭）：用显卡实时折射窗口后面的画面，边缘弯折并带轻微色散；画面不变时不重绘
- 🧭 **布局预设**：macOS、Windows 11 / 10、经典任务栏、Ubuntu、GNOME、ChromeOS、elementary、Linux Mint、右侧 Dock、触控、紧凑，一键切换，可退回
- 🔍 **应用面板**：常用 / 全部 / 字母 / 类型四种分类，搜索支持拼音首字母，网格、列表、全屏、开始菜单、分栏、紧凑列表、聚焦搜索七种样式；只列应用程序，不混入卸载程序、文档和网址
- 🪄 **窗口动画**：打开、关闭、最小化、还原时的神奇效果（默认开启），拖动窗口时晃动（默认关闭）
- 📏 **顶栏**：可放在顶部或作为底部任务栏；开始按钮、任务图标、当前应用菜单、托盘图标、输入法、电池、网络、音量、时钟、虚拟桌面；任务图标和窗口按钮可拖动排序；可分组成胶囊
- 📊 **资源监视**：处理器（含每个核心）、内存、显卡、网络、磁盘、电池和占用最多的应用；从控制中心或 `sysmon` 插件打开，关闭后不采样
- 🖱️ **触发角**：鼠标停在屏幕四角时打开应用面板、控制中心、通知中心、任务视图、显示桌面、锁屏等（默认关闭）
- 🎛️ **控制中心**：Wi-Fi、蓝牙、深色模式、亮度、音量与输出设备、媒体控制、电池详情、资源占用等 30 个模块，显示哪些、顺序如何都可自定义
- 🏝️ **灵动岛**：由插件提供，多个活动同时显示：音乐与歌词、倒计时、秒表、下载进度、麦克风与摄像头占用；没有活动时悬停也能展开，里面有倒计时、剪贴板记录（只在内存里）和文件暂存；音量、充电、低电量、耳机切换、断网、大写锁定、勿扰等提示，每项都有开关
- 🔔 **通知**：横幅、独立的通知中心（按应用堆叠、展开、清除、单独静音）。需要在 Windows「设置 → 隐私 → 通知」中允许；未允许时继续使用系统通知
- ⚙️ **设置窗口**：可拖动、最小化、拉高；插件有各自的设置页

## 🚀 使用

| 操作 | 方法 |
| --- | --- |
| ▶️ 启动 | 双击 `deskglaze.exe`（系统任务栏会隐藏） |
| ⏹️ 退出并恢复任务栏 | 顶栏最左侧图标 → 退出并恢复系统任务栏 |
| 🛟 **应急恢复** | 双击 `恢复系统任务栏.cmd`（与 exe 放在同一文件夹），或运行 `deskglaze.exe --restore` |
| 🛡️ 控制管理员窗口 | 默认开启，首次启动会弹出一次 UAC；点「否」则自动关闭，之后可在 设置 → 系统 中重新打开 |
| 🔁 开机自启 | 设置中打开「登录时自动启动」（默认关闭） |

目前还没有发布安装包，请先[自行构建](#-构建)。

## 🧩 插件

插件可以显示在顶栏、Dock 或灵动岛。最简单的插件只要几行：

```ini
name=系统监视
icon=E9D9
text={cpu}%  {mem}%
every=2
menu=任务管理器 | open=taskmgr.exe
```

自带 `sysmon`、`netspeed`、`disk`、`links`、`music`、`lyrics`、`island`、`dock-clock`、`dock-cpu`、`dock-music`，默认全部关闭，在「设置 → 插件」中打开。

📖 完整写法见 [插件编写说明](plugins/README.md)。

## 🎨 自定义

顶栏最左侧图标 → 设置，或右键 Dock 空白处。

- **Dock**：底部 / 左侧 / 右侧或隐藏；图标大小、宽度、高度、间距、圆角、边距、对齐、放大倍数、中键动作；右键图标可更换图片
- **图标**：Dock、应用面板、回收站、系统标志、控制中心等都可更换；把与应用同名的图片放进图标文件夹会自动使用；可统一成圆角方块
- **顶栏颜色**：透明时文字按壁纸明暗自动变黑或变白；窗口最大化时可选不变（同 macOS）、加深、跟随窗口颜色、黑色
- **顶栏**：每个模块放在左 / 中 / 右或隐藏，并可调整顺序；高度、宽度、悬浮、圆角、字号、时间格式、托盘图标数量
- **面板**：控制中心、通知中心、日历、菜单和应用面板的材质、浓度、圆角；应用面板可单独设置布局、大小和图标
- **通知**：横幅位置、停留时间、勿扰
- **快捷键**：在 `config.ini` 中添加，如 `hotkey=ctrl+alt+t|wt.exe`；目标还可以写 `:apps`、`:control`、`:monitor`、`:settings`、`:autohide`

配置和日志在 `%APPDATA%\DeskGlaze\`。

## 🗺️ 计划

- [x] 底部 Dock + 顶栏
- [x] 插件系统
- [x] 布局预设：经典任务栏、侧边 Dock 等
- [ ] **更多美化模块**：系统终端、窗口标题栏与关闭按钮等，作为独立的可选模块提供

## 🔨 构建

需要 Windows 11 和 [Rust](https://rustup.rs/)。

```sh
git clone https://github.com/perfree/deskglaze.git
cd deskglaze
cargo test
cargo build --release
```

生成的程序是 `target\release\deskglaze.exe`。把它和 `plugins\` 文件夹、`dist\恢复系统任务栏.cmd` 放在同一文件夹即可使用。

## ⚠️ 已知限制

<details>
<summary>点击展开</summary>

- 默认的液态玻璃边缘折射的是桌面壁纸，窗口内容只会被模糊；要折射窗口，请打开「真正的液态玻璃」
- 打开「真正的液态玻璃」后，截图和录屏里看不到 Dock 与面板（否则玻璃会折射到自己），内存多占约 50 MB
- 多显示器时只显示在主屏
- 通知横幅不支持按钮和快捷回复，可在系统通知中心操作
- 神奇效果用于从 Dock 操作的窗口和标题栏按钮；Alt+F4、Win+D 等快捷键，以及自带透明效果的窗口仍用系统动画
- 只有使用传统菜单栏的程序能把自己的菜单显示在顶栏，其余程序显示通用的编辑 / 窗口菜单
- 以管理员身份运行的窗口需要「允许控制管理员窗口」才能最小化、最大化、还原和关闭，顶栏里的应用菜单对它们仍然无效。该功能会在 `Program Files\DeskGlaze` 放置一个助手并登记计划任务；不再需要时，先在设置中关闭，再点「移除管理员助手」。标准（非管理员）账户不支持
- Explorer 仍在运行（桌面和文件管理需要它），其内存占用不会消失
- 托盘、进度条、跳转列表、通知变化检测用到了未公开的系统行为，Windows 大版本更新后可能需要适配

</details>

## 💖 致谢

设计时参考了 MacDock、glassbar、WiMac、AetherShell、ManagedShell、RetroBar 的公开思路，未复制其代码。

## 📄 许可证

[MIT](LICENSE) © perfree

<div align="center">
<br>

**喜欢的话，点个 ⭐ 支持一下吧！**

</div>
