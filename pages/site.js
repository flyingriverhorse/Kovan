'use strict';
{
const $ = (q, all) => all ? [...document.querySelectorAll(q)] : document.querySelector(q);
const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
const mix = (a, b, f) => a + (b - a) * f;
const smooth = f => f * f * f * (f * (f * 6 - 15) + 10);

/* ---- The scene ----
   A pose says which point of the 1600x960 desktop (fx, fy) stands at which place of the
   screen (vx, vy, parts of it), how large (k), how turned (rx, ry, rz) and how far its
   layers are pulled apart (g). Scrolling goes from one pose to the next. */
const wide = [
  {fx: 800, fy: 0, vx: .5, vy: .63, k: .98, rx: 20, ry: 0, rz: 0, g: 0},
  {fx: 1330, fy: 560, vx: .67, vy: .52, k: 1.02, rx: 3, ry: -17, rz: 0, g: .3},
  {fx: 800, fy: 470, vx: .69, vy: .53, k: .68, rx: 46, ry: 0, rz: -27, g: 1},
  {fx: 590, fy: 420, vx: .665, vy: .53, k: .86, rx: 9, ry: 13, rz: 0, g: .5},
  {fx: 1310, fy: 610, vx: .66, vy: .52, k: 1.2, rx: 4, ry: -19, rz: 0, g: .8},
  {fx: 800, fy: 480, vx: .66, vy: .53, k: .66, rx: 0, ry: 0, rz: 0, g: 0},
];
const narrow = [
  {fx: 1010, fy: 0, vx: .5, vy: .68, k: 1.4, rx: 16, ry: 0, rz: 0, g: 0},
  {fx: 1392, fy: 620, vx: .5, vy: .35, k: 3.4, rx: 3, ry: -12, rz: 0, g: .1},
  {fx: 600, fy: 470, vx: .5, vy: .37, k: 1.36, rx: 48, ry: 0, rz: -30, g: 1},
  {fx: 715, fy: 440, vx: .5, vy: .37, k: 1.8, rx: 12, ry: 14, rz: 0, g: .4},
  {fx: 1394, fy: 620, vx: .5, vy: .36, k: 3, rx: 4, ry: -14, rz: 0, g: .4},
  {fx: 800, fy: 480, vx: .5, vy: .36, k: 1.02, rx: 0, ry: 0, rz: 0, g: 0},
];
const path = [[2.3, 760, 620], [2.6, 330, 214], [2.75, 330, 290], [2.95, 900, 520], [3.5, 960, 640], [4.1, 1240, 684], [4.6, 1240, 684]];
const job = 'Find the December invoices in Downloads, add them up in my list and file them.';
const scene = $('.scene'), rig = $('.rig'), hero = $('.hero'), says = $('.says li', true), hand = $('.hand');
const typed = $('.typed'), calm = matchMedia('(prefers-reduced-motion: reduce)');

function place(t) {
  const W = innerWidth, H = $('.pin').clientHeight, small = W <= 900, poses = small ? narrow : wide;
  const i = Math.min(4, Math.floor(t)), f = smooth(clamp((t - i - .06) / .88));
  const p = {}; for (const k in poses[0]) p[k] = mix(poses[i][k], poses[i + 1][k], f);
  if (i === 0) p.vy = mix((hero.offsetHeight + (small ? 26 : 44)) / H, poses[1].vy, f);
  const unit = small ? Math.min(W, 560) / 1600 : Math.min(W / 1600, H / 900);
  rig.style.setProperty('--g', p.g.toFixed(3));
  rig.style.transform = `translate(${((p.vx - .5) * W).toFixed(1)}px,${((p.vy - .5) * H).toFixed(1)}px) scale(${(unit * p.k).toFixed(4)}) rotateX(${p.rx.toFixed(2)}deg) rotateY(${p.ry.toFixed(2)}deg) rotateZ(${p.rz.toFixed(2)}deg) translate(${(800 - p.fx).toFixed(1)}px,${(480 - p.fy).toFixed(1)}px)`;
  const out = clamp(t / .42);
  hero.style.opacity = 1 - out; hero.style.transform = `translateY(${-out * 60}px)`;
  hero.style.visibility = out < 1 ? '' : 'hidden';
  $('.veil').style.opacity = clamp((t - .5) * 3) * clamp((4.8 - t) * 4);
  says.forEach((s, n) => s.classList.toggle('on', t > .55 && Math.round(t) === n + 1));
}
function play(t) {
  const n = Math.round(clamp((t - .45) / .7) * job.length), sent = t > 1.42;
  typed.textContent = sent ? '' : job.slice(0, n);
  $('.box em').hidden = !sent && n > 0; $('.caret').hidden = sent;
  $('.idle').classList.toggle('off', sent);
  $('.talk>*', true).forEach(e => e.classList.toggle('on', t >= +e.dataset.at));
  $('.marks').classList.toggle('on', t > 1.55 && t < 2.55);
  $('.inv', true).forEach((e, k) => { e.classList.toggle('hit', t > 1.6 && t < 4.5); e.classList.toggle('gone', t > 4.5); });
  $('.new', true).forEach(e => e.classList.toggle('gone', t <= 4.5));
  $('.row', true).forEach((e, k) => e.classList.toggle('on', t > 2.92 + k * .09));
  $('.light').classList.toggle('on', t > 1.42 && t < 4.8);
  $('.light').classList.toggle('waits', t > 3.35 && t < 4.52);
  $('.card').classList.toggle('on', t > 3.35 && t < 4.52);
  hand.classList.toggle('on', t > 2.4 && t < 4.6);
  let a = path[0], b = path.at(-1);
  for (let k = 1; k < path.length; k++) if (t < path[k][0]) { a = path[k - 1]; b = path[k]; break; } else a = path[k];
  const f = b[0] > a[0] ? smooth(clamp((t - a[0]) / (b[0] - a[0]))) : 1;
  hand.style.transform = `translate3d(${mix(a[1], b[1], f)}px,${mix(a[2], b[2], f)}px,calc(12px + var(--g)*345px))`;
}
function still() {
  const w = Math.min(innerWidth - 40, 1240), s = w / 1600;
  rig.style.transform = `scale(${s})`; rig.style.marginInline = `calc((100% - ${w}px)/2)`; rig.style.marginBottom = `${960 * s - 960 + 60}px`;
  play(3.6);
}
/* The scene follows the scroll position with a little weight, so a wheel's jumps are not seen */
let now = -1, before = 0, running = false;
const goal = () => { const r = scene.getBoundingClientRect(); return Math.min(5, clamp(-r.top / (r.height - innerHeight)) * 5.25); };
function draw(time) {
  if (calm.matches) { running = false; return; }
  const to = goal(), dt = Math.min(50, time - before || 16);
  before = time;
  now = now < 0 || Math.abs(to - now) > 2.5 ? to : now + (to - now) * (1 - Math.exp(-dt / 170));
  const there = Math.abs(to - now) < .0008;
  if (there) now = to;
  rig.classList.toggle('moving', !there);
  place(now); play(now);
  running = !there;
  if (running) requestAnimationFrame(draw);
}
const ask = () => { if (!running && now !== goal()) { running = true; before = 0; requestAnimationFrame(draw); } };
function start() {
  document.documentElement.classList.toggle('still', calm.matches);
  rig.removeAttribute('style'); hero.removeAttribute('style'); now = -1;
  calm.matches ? still() : ask();
}
addEventListener('scroll', ask, {passive: true});
addEventListener('resize', start); calm.addEventListener('change', start); start();

/* ---- The three modes ---- the number is the first mode that no longer asks */
const acts = [
  ['Looking at a window or a page', 0], ['Clicking an ordinary button', 1], ['Typing in a field', 1],
  ['Running a command', 2], ['Writing a file', 2], ['Moving or deleting many files', 2],
  ['Reading the clipboard', 2], ['Pressing Send, Pay or Delete', 2],
  ['Filling in your card', 3], ['Saving a recipe', 3], ['Wiping a disk and the like', 3],
];
const notes = [
  'Every click and every word waits for you. Good for the first days, or for work you want to watch closely.',
  'The usual choice. Ordinary clicks and typing go on; what changes files, runs commands or cannot be taken back waits for you.',
  'For long jobs you trust. If you have chosen a second model, what it objects to is asked as well. Kovan returns to Balanced each time it opens.',
];
const goes = $('#goes'), asks = $('#asks');
const items = acts.map(([text]) => { const li = document.createElement('li'); li.textContent = text; return li; });
function mode(m, move) {
  const old = items.map(e => e.getBoundingClientRect());
  items.forEach((e, k) => (m >= acts[k][1] ? goes : asks).append(e));
  $('#modenote').textContent = notes[m];
  if (!move || calm.matches) return;
  items.forEach((e, k) => {
    const now = e.getBoundingClientRect(), x = old[k].left - now.left, y = old[k].top - now.top;
    if (x || y) e.animate([{transform: `translate(${x}px,${y}px)`}, {transform: 'none'}], {duration: 420, easing: 'cubic-bezier(.2,.8,.2,1)'});
  });
}
$('.modes input', true).forEach(r => r.addEventListener('change', () => mode(+r.value, true)));
mode(+$('.modes input:checked').value);
}
