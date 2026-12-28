// space 事件的 dock.items 是每个图标在屏幕上的位置，desk.dock.poke(id, { x, y }) 把它往那边拨一下，回弹由主程序画
const SIZE = 56, FAR = 46, STEP = 16;
const REACH = 260, HOLD = 90, BACK = 320; // 伸出去、按住、收回来各多久（毫秒）
let space = null, busy = false;

// 从屏幕里面伸向 Dock：Dock 在底边时从上往下，在左右两侧时横着伸
const inward = pos => pos === 1 ? [1, 0] : pos === 2 ? [-1, 0] : [0, -1];

function paw([ox, oy]) {
  const c = SIZE / 2, dots = [`circle ${c} ${c} 21 #F2B872`, `circle ${c + ox * 5} ${c + oy * 5} 9 #E88F8F`];
  // 四个脚趾朝着图标
  for (const a of [-0.95, -0.32, 0.32, 0.95]) {
    const x = -ox * Math.cos(a) - oy * Math.sin(a), y = -oy * Math.cos(a) + ox * Math.sin(a);
    dots.push(`circle ${(c + x * 17).toFixed(1)} ${(c + y * 17).toFixed(1)} 8 #F2B872`, `circle ${(c + x * 18).toFixed(1)} ${(c + y * 18).toFixed(1)} 4 #E88F8F`);
  }
  return dots;
}

function poke() {
  const all = (space?.dock?.items ?? []).filter(i => i.kind === 'app' || i.kind === 'group');
  if (busy || !all.length || space.full || space.saver || space.idle) return;
  busy = true;
  const one = all[Math.floor(Math.random() * all.length)], side = Math.random() < 0.5 ? -1 : 1;
  const out = inward(space.dock.pos), draw = paw(out), start = Date.now();
  let hit = false;
  const step = () => {
    const t = Date.now() - start;
    // 每一步都照最新的位置来：鼠标经过时图标会变大、挪开
    const icon = space?.dock?.items?.find(i => i.id === one.id);
    if (!icon || t >= REACH + HOLD + BACK) { desk.layer('paw', null); busy = false; return; }
    const near = t < REACH ? 1 - (1 - t / REACH) ** 3 : t < REACH + HOLD ? 1 : 1 - ((t - REACH - HOLD) / BACK) ** 2;
    if (!hit && t >= REACH * 0.8) {
      hit = true;
      // 顺着 Dock 往一边拨，再往里按一点
      const slide = side * icon.w * 0.35;
      desk.dock.poke(icon.id, out[0] ? { x: -out[0] * 6, y: slide } : { x: slide, y: 6 });
    }
    const gap = icon.w / 2 + 12 + FAR * (1 - near);
    desk.layer('paw', { x: icon.x + icon.w / 2 + out[0] * gap - SIZE / 2, y: icon.y + icon.h / 2 + out[1] * gap - SIZE / 2, w: SIZE, h: SIZE, hit: false, draw });
    setTimeout(step, STEP);
  };
  step();
}

let first = true;
desk.on('space', s => { space = s; if (first && s.dock?.items?.length) { first = false; setTimeout(poke, 800); } });
setInterval(poke, 6000);
