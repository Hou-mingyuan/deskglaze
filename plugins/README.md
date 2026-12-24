# 插件编写说明

每个插件是一个文件夹，里面放一个 UTF-8 编码的 `plugin.ini`。文件夹名就是插件标识。

放在以下任一位置，然后在「设置 → 插件」点「重新载入」并打开开关（默认全部关闭）：

- `%APPDATA%\DeskGlaze\plugins\`（自己写的放这里）
- `deskglaze.exe` 旁边的 `plugins\`（自带插件）

## 两种写法

**只用内置变量**：不启动任何进程，开销最小，优先用这种。

```
name=系统监视
icon=E9D9
text={cpu}%  {mem}%
every=2
menu=任务管理器 | open=taskmgr.exe
```

**运行脚本**：定时运行命令，读取输出，进程随即退出。

```
name=磁盘空间
run=powershell.exe -NoProfile -ExecutionPolicy Bypass -File "{dir}\disk.ps1"
every=1800
timeout=20
memory=160
```

输出的第一行显示在顶栏，单独一行 `---` 之后的每行是一个菜单项。

## plugin.ini

| 键 | 含义 | 默认 |
| --- | --- | --- |
| `name` / `desc` | 名称 / 设置页里的说明 | 文件夹名 |
| `place` | `bar` 顶栏、`dock` Dock 小组件、`island` 灵动岛 | `bar` |
| `icon` | Segoe Fluent Icons 图标的十六进制编码，如 `E9D9` | 无 |
| `text` | 显示的文字，可含变量 | |
| `sub` | 小字，仅 Dock 小组件 | |
| `value` | 0–100，Dock 小组件显示成圆环 | |
| `color` | 文字或圆环颜色，如 `#30D158`，留空跟随主题 | |
| `cover=1` | 显示正在播放的封面（Dock、灵动岛） | |
| `anim=bars` | 随音量跳动的音柱（顶栏、灵动岛） | |
| `lyrics=online` | 本地没有歌词时，把歌名和歌手发给 lrclib.net 查询。启用后对灵动岛同样有效 | 只用本地 |
| `flash_名称` | 灵动岛的内置功能，`1` 打开、`0` 关闭：`volume` 音量、`power` 充电、`low` 低电量、`device` 输出设备、`net` 网络、`lock` 大写锁定、`dnd` 勿扰、`jobs` 应用进度、`mic` 麦克风与摄像头占用、`note` 通知、`clip` 复制的网址、`hist` 记录复制过的文字、`idle` 没有活动时也显示 | 只有 `volume`、`power`、`hist` 打开 |
| `run` | 要运行的命令，`{dir}` 是插件文件夹 | |
| `panel=monitor` | 点击时打开内置的资源监视面板，右键仍是菜单 | |
| `every` | 刷新间隔秒数，`5m` 表示 5 分钟。0 = 只在载入时执行一次；脚本最小 5 | 0 |
| `timeout` | 脚本超时秒数，1–60 | 10 |
| `memory` | 脚本内存上限 MB，16–512 | 128 |
| `menu` | 菜单项，可写多行；文字为空的不显示 | |
| `set` | 设置项，可写多行，见下节 | |

灵动岛可以同时启用多个插件：一个显示在胶囊里，其余缩成旁边的小圆点，滚轮或点击切换。

## 设置界面

写几行 `set=`，插件列表里就会出现齿轮按钮，点开是这个插件自己的设置页：

```
text={@show}
color={@color}
every={@every}
set=show  | 显示     | choice 处理器:{cpu}%; 内存:{mem}%
set=every | 刷新间隔 | slider 1 10 1 2 秒
set=color | 颜色     | color
```

格式是 `set=键 | 名称 | 类型与参数`，在其他行里用 `{@键}` 取值：

| 类型 | 写法 | 取到的值 |
| --- | --- | --- |
| 开关 | `switch 1`（默认值） | `1` 或 `0` |
| 滑块 | `slider 最小 最大 步长 默认 单位` | 数字 |
| 单选 | `choice 文字:值; 文字:值`，第一项是默认 | 选中项的值 |
| 颜色 | `color`，可跟默认值 | `#RRGGBB`，自动时为空 |
| 文本 | `text 默认值` | 输入的内容（引号会被去掉） |

用户的选择存在 `config.ini` 里，不会改动插件文件。

## 变量

- 系统：`{cpu}` `{mem}` `{mem_used}` `{mem_total}` `{down}` `{up}` `{battery}` `{disk_free}` `{uptime}` `{self}`（本程序占用的内存）
- 时间：`{time:HH:mm}`，格式同顶栏时钟，如 `{time:M月d日 ddd}`
- 音乐：`{music}` `{title}` `{artist}` `{lyric}` `{progress}`（0–100）`{played}`。切歌、暂停、换句时自动更新，不需要写 `every`（`{progress}` `{played}` 需要）；没有音乐时隐藏

## 菜单项与脚本输出

```
文字 | icon=E9D9 color=#FF453A open="目标" args="参数" value=60 refresh
```

- `open`：程序、文件、文件夹、网址或 `ms-settings:`，支持 `%APPDATA%` 这类环境变量
- `open=:prev` / `:playpause` / `:next`：控制音乐
- `refresh`：点击后立即重新运行插件
- 单独一行 `---`：分隔线

## 资源限制

脚本排队执行，同一时刻最多一个；低优先级，CPU 不超过 25%，超出内存上限或超时会连同子进程一起结束。连续失败 3 次后暂停，重新载入即可恢复。有全屏程序时暂停，省电模式下脚本间隔延长到 4 倍。

这些限制只管资源，**不是安全沙箱**：脚本拥有和你一样的权限，只启用信任的插件。

## 歌词文件

放在 `%APPDATA%\DeskGlaze\lyrics\歌手 - 歌名.lrc`，UTF-8 编码。文件名不能用的字符换成 `_`。
