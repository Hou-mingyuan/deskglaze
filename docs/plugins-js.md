# JS 插件、主题和界面扩展（能力版本 4）

这里只讲新增的部分。`run=` 脚本、`text=` 变量等原有写法不变，见[插件编写说明](https://github.com/perfree/deskglaze-plugins/blob/main/docs/writing.md)。

能直接跑的例子在 [`examples/plugins`](../examples/plugins)：复制到 `%APPDATA%\DeskGlaze\plugins\`，在「设置 → 插件」里打开。改了文件会自动重新载入，出错的行号在插件设置页的「最近的日志」里。

| 例子 | 演示 |
|---|---|
| `js-demo` | 顶栏、面板、灵动岛、提醒、保存数据 |
| `js-widgets` | 开关、滑块、分段、分栏、画布 |
| `js-clock` | 代替顶栏的时钟，控制中心里的滑块 |
| `js-search` | 往应用面板的搜索里加结果 |
| `theme-paper` | 主题，不需要程序 |

## 清单 plugin.ini

```ini
name=我的插件
version=1.0.0
# 需要的能力版本：用到本文的写法就写 4，旧版主程序会提示更新
api=4
js=main.js
permissions=net
panel=custom
```

| 键 | 说明 |
|---|---|
| `js` | 常驻脚本的文件名，放在插件文件夹里。和 `run=` 都写时用 `js` |
| `permissions` | 逗号隔开：`net` 联网，`run` 运行程序，`window` 当前窗口的标题，`media` 正在播放的歌曲 |
| `replaces` | 代替顶栏的内置模块，如 `clock`。可写 `app menu tray desks ime status notif clock start tasks user`；没有内容时原来的照常显示 |
| `control` | 放进控制中心：`tile` 方块，`row` 整行，`button` 小按钮 |
| `search` | 写 `1` 就能往应用面板的搜索里加结果 |
| `search_key` | 只在输入「前缀 内容」时才问这个插件 |
| `look_…` | 主题，见下 |

权限只约束 JS 插件。`run=` 插件直接运行程序，拥有和用户一样的权限，声明只供参考。

## 脚本

所有 JS 插件跑在一个单独的进程里，互相隔离，出错不影响主程序。每个插件最多用 32 MB 内存，一次回调最多 2 秒，连续超时 3 次会被停掉。没有 DOM，也没有 Node 的模块；可以用顶层 `await`、`setTimeout`、`setInterval`、`console` 和 `fetch`。

```js
let n = desk.storage.get('n', 0);
const draw = () => {
  desk.bar({ text: `${n} 杯`, icon: 'EC32' });
  desk.panel([{ tag: 'button', text: '喝一杯', act: 'add' }]);
};
desk.on('act', ({ act }) => {
  if (act === 'add') desk.storage.set('n', ++n);
  draw();
});
draw();
```

| 接口 | 说明 |
|---|---|
| `desk.bar({text, icon, color, act, open})` | 顶栏内容。没有面板的插件，点一下会发 `act` 或打开 `open` |
| `desk.sub(文字)` | Dock 小组件的第二行 |
| `desk.menu([{text, act, open, sep}])` | 右键菜单 |
| `desk.panel([元素…])` | 面板，元素写成 `{tag:'row', text, …}`，选项与 `ui=` 同名 |
| `desk.island({text, sub, icon, value, level})` | 灵动岛，`null` 是下岛；清单要写 `island=1` |
| `desk.control({text, sub, icon, check, value, act})` | 控制中心里的内容。写 `check` 是开关；`row` 写了 `value`（0–100）是滑块 |
| `desk.notify({title, sub, icon})` | 提醒，十分钟内最多 5 条 |
| `desk.open(目标, 参数)` | 打开网址或 `:命令`；打开程序要 `run` 权限 |
| `desk.run(命令, {timeout})` | 运行命令并返回输出，要 `run` 权限 |
| `desk.storage.get(键, 默认) / set / remove` | 保存数据，每个插件最多 1 MB |
| `desk.readText(文件名)` | 读插件文件夹里的文字文件 |
| `desk.settings / lang / dark / api` | 设置的当前值、语言、是否深色、能力版本 |

`fetch` 只能访问 `https` 和本机的 `http`，返回内容最多 1 MB。

`desk.on(事件, 函数)`：

| 事件 | 内容 |
|---|---|
| `act` | `{act, text}`，点了什么、输入了什么。`desk.control` 没写 `act` 时是 `control` |
| `set` | 设置变了，`desk.settings` 已经是新的 |
| `theme` | `{dark}` |
| `show` / `hide` | 面板打开、关上 |
| `window` | `{title, exe}`，要 `window` 权限 |
| `media` | `{title, artist, playing}`，要 `media` 权限 |
| `search` | `{q}`，返回结果数组，可以是 `async` |

搜索结果每个插件最多 6 条：`{text, sub, icon}` 加上 `open`、`act`、`copy`（复制文字）之一。

## 命令

`desk.open`、`open=` 和快捷键共用：`:apps :settings :control :monitor :autohide :notes :calendar :tasks :desktop :lock :dnd :dark :prev :playpause :next :plugin:插件标识`

## 新的面板元素

`ui=`、脚本输出和 `desk.panel` 都能用。操作后收到 `act`，`text` 是新的值。

```
switch 声音 | check=1 act=sound
slider 时长 | value=25 min=5 max=60 step=5 right="25 分钟" act=mins
select | options="天,周,月" value=周 act=range
columns | cols=2
text 左边
col
text 右边
end
canvas | size=80 w=200 act=pick draw="rect 0 0 200 80 8 track; text 0 30 200 20 14 c fg 你好"
```

- JS 里分栏写 `{tag:'columns', items:[[…],[…]]}`，最多 4 栏，不能再套分栏；`options`、`draw` 可以直接给数组。
- 滑块拖动时，JS 插件约每 100 毫秒收到一次，松手必定收到最终值；`run=` 插件只在松手时收到。
- 画布的 `size` 是高度，`w` 是自己用的坐标宽度，按比例缩放。点击时 `text` 是 `x,y`。

| 画布指令 | 参数 |
|---|---|
| `rect` | x y 宽 高 圆角 颜色 |
| `line` | x1 y1 x2 y2 粗细 颜色 |
| `circle` | x y 半径 颜色 |
| `ring` | x y 半径 粗细 比例(0–1) 颜色 |
| `text` | x y 宽 高 字号 `l`/`c`/`r` 颜色 文字 |
| `poly` | 粗细 颜色 x1 y1 x2 y2 … |
| `icon` | x y 大小 图标编号 颜色 |

颜色写 `#RRGGBB`，或跟随主题的 `fg`、`fg2`、`accent`、`track`。

## 主题

只写 `look_` 的插件就是主题：启用时换上，停用后恢复。用户自己改过的那几项以用户的为准。

```ini
name=纸张主题
api=4
set=color | 强调色 | color #B4552D
# 深色、浅色模式各自的 底色,文字
look_dark=2B2520,F1E6D6
look_light=F7F0E3,4A3B2A
look_accent={@color}
look_bar_h=34
look_bar_gap=6
```

其余名称与 `config.ini` 里的外观选项相同，例如 `style alpha blur bar_style bar_radius bar_font bar_pill panel_radius icon gap radius magnify dot_style icon_look font edge shadow speed`。只能改外观，系统行为和隐私相关的开关改不了。

主题里想换图标、时钟、控制中心？把 `look_` 和 `js`、`replaces`、`control` 写在同一个插件里就行。
