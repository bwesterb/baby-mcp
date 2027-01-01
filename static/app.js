// baby-mcp pages: one small script; each part runs only on its own page.
'use strict';
async function post(url, body) {
  const r = await fetch(url, {method: 'POST', headers: {'content-type': 'application/json'}, body: JSON.stringify(body)});
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error_description || j.error || ('HTTP ' + r.status));
  return j;
}
const say = (m) => document.getElementById('status').textContent = m;
const $ = (id) => document.getElementById(id);

// The home-screen icon's badge: things that need you now (see /push/badge);
// and close notifications that no longer apply (a cleared attention, a feed
// that happened).
if ('setAppBadge' in navigator || 'serviceWorker' in navigator) {
  fetch('/push/badge', {cache: 'no-store'})
    .then((r) => r.ok ? r.json() : null)
    .then(async (j) => {
      if (!j) return;
      if ('setAppBadge' in navigator) {
        try { await (j.count ? navigator.setAppBadge(j.count) : navigator.clearAppBadge()); } catch (e) { /* not allowed */ }
      }
      const reg = 'serviceWorker' in navigator && await navigator.serviceWorker.getRegistration();
      if (reg && reg.getNotifications && Array.isArray(j.groups)) {
        // Not one that just arrived (with the app open it isn't shown as a
        // banner, and the page reloads on changes and every minute).
        const fresh = (n) => n.data && n.data.at > Date.now() - 60 * 1000;
        for (const n of await reg.getNotifications()) {
          if (!fresh(n) && !j.groups.includes((n.data && n.data.group) || n.tag)) n.close();
        }
      }
    })
    .catch(() => {});
}

// Log in with a passkey.
if ($('login')) {
  $('login').onclick = async () => {
    try {
      say('Waiting for passkey…');
      const o = await post('/auth/login/begin', {next: $('login').dataset.next});
      const cred = await navigator.credentials.get({publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(o.options.publicKey)});
      const r = await post('/auth/login/finish', {id: o.id, credential: cred.toJSON()});
      location.href = r.redirect;
    } catch (e) { say('Login failed: ' + e.message); }
  };
}

// Enroll a passkey.
if ($('enroll')) {
  $('enroll').onclick = async () => {
    try {
      const name = $('name').value.trim();
      if (!name) { say('Give it a name first.'); return; }
      say('Waiting for passkey…');
      const o = await post('/auth/enroll/begin', {token: $('enroll').dataset.token, name});
      const cred = await navigator.credentials.create({publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(o.options.publicKey)});
      const r = await post('/auth/enroll/finish', {id: o.id, credential: cred.toJSON()});
      location.href = r.redirect;
    } catch (e) { say('Failed: ' + e.message); }
  };
}

// Notifications: this device, and the choices.
if ($('push')) {
  const KEY = document.getElementById('push').dataset.key;
  const dev = (m) => document.getElementById('dev').textContent = m;
  const show = (id, on) => document.getElementById(id).hidden = !on;
  function key(s) {
    s = s.replace(/-/g, '+').replace(/_/g, '/');
    s += '='.repeat((4 - s.length % 4) % 4);
    return Uint8Array.from(atob(s), c => c.charCodeAt(0));
  }
  async function refresh() {
    if (!('serviceWorker' in navigator) || !('PushManager' in window) || !('Notification' in window)) {
      dev('Notifications are not available here. On an iPhone: in Safari, Share → Add to Home Screen, then open the app from the home screen and come back to this page.');
      return;
    }
    const reg = await navigator.serviceWorker.register('/sw.js');
    await navigator.serviceWorker.ready;
    const sub = await reg.pushManager.getSubscription();
    if (sub && Notification.permission === 'granted') {
      await post('/push/subscribe', sub.toJSON()).catch(() => {});
      dev('On for this device.');
      show('on', false); show('off', true); show('test', true);
    } else if (Notification.permission === 'denied') {
      dev('Notifications are blocked for this site in the browser or phone settings.');
      show('on', false); show('off', false); show('test', false);
    } else {
      dev('Off for this device.');
      show('on', true); show('off', false); show('test', false);
    }
  }
  document.getElementById('on').onclick = async () => {
    try {
      const perm = await Notification.requestPermission();
      if (perm !== 'granted') { say('Not allowed.'); return refresh(); }
      const reg = await navigator.serviceWorker.ready;
      const sub = await reg.pushManager.subscribe({userVisibleOnly: true, applicationServerKey: key(KEY)});
      await post('/push/subscribe', sub.toJSON());
      say('Turned on.');
      location.reload();
    } catch (e) { say('Could not turn on: ' + e.message); }
  };
  document.getElementById('off').onclick = async () => {
    try {
      const reg = await navigator.serviceWorker.ready;
      const sub = await reg.pushManager.getSubscription();
      if (sub) { await post('/push/unsubscribe', {endpoint: sub.endpoint}); await sub.unsubscribe(); }
      location.reload();
    } catch (e) { say('Could not turn off: ' + e.message); }
  };
  document.getElementById('test').onclick = async () => {
    try {
      const r = await post('/push/test', {});
      say(r.sent ? 'Sent to ' + r.sent + ' device(s).' : 'No device accepted it; see the list below.');
    } catch (e) { say('Could not send: ' + e.message); }
  };
  for (const box of document.querySelectorAll('input[data-kind]')) {
    box.onchange = async () => {
      const note = document.getElementById('saved');
      try {
        await post('/push/prefs', {kind: box.dataset.kind, enabled: box.checked});
        note.textContent = 'Saved.';
      } catch (e) {
        box.checked = !box.checked;
        note.textContent = 'Could not save: ' + e.message;
      }
    };
  }
  refresh().catch(e => dev('Error: ' + e.message));
}

// Pull to refresh in the installed app (iOS gives home-screen apps none;
// a browser tab keeps its own).
(() => {
  const standalone = navigator.standalone === true || matchMedia('(display-mode: standalone)').matches;
  if (!standalone || !('ontouchstart' in window)) return;
  const el = document.createElement('div');
  el.id = 'ptr';
  el.textContent = '↓';
  document.body.prepend(el);
  const ready = 70;
  let start = null, startX = 0, dist = 0, decided = false;
  const show = (d) => {
    el.style.transform = `translateY(${Math.min(d, 110) - 44}px)`;
    el.style.opacity = String(Math.min(1, d / ready));
    el.textContent = d >= ready ? '↻' : '↓';
  };
  addEventListener('touchstart', (e) => {
    // Not on the timeline (it scrolls sideways; a drag there may dip down).
    const onStrip = e.target instanceof Element && e.target.closest('.tl-scroll');
    start = window.scrollY <= 0 && e.touches.length === 1 && !onStrip ? e.touches[0].clientY : null;
    startX = e.touches[0].clientX;
    dist = 0;
    decided = false;
  }, {passive: true});
  addEventListener('touchmove', (e) => {
    if (start === null) return;
    const dx = e.touches[0].clientX - startX;
    dist = e.touches[0].clientY - start;
    // Decide once it has moved a little: mostly sideways is no pull.
    if (!decided && Math.hypot(dx, dist) > 10) {
      decided = true;
      if (Math.abs(dx) > Math.abs(dist)) {
        start = null;
        dist = 0;
        return;
      }
    }
    if (decided && dist > 0) show(dist);
  }, {passive: true});
  addEventListener('touchend', () => {
    if (start !== null && dist >= ready) {
      el.classList.add('busy');
      location.reload();
    } else {
      el.style.transform = '';
      el.style.opacity = '0';
    }
    start = null;
    dist = 0;
  });
})();

// The timeline: one long strip from the day of birth to the hours ahead,
// scrolling sideways. Days load as they come into view (and far ones are
// dropped); the log below follows the day in view; pinch (or ctrl + wheel)
// changes the scale. Opens with "now" in view, on the day of `?day=`, or
// where it was before a recent reload.
(() => {
  const tl = $('tl');
  if (!tl) return;
  const d = tl.dataset, svg = tl.querySelector('svg.tl'), log = $('daylog');
  const SVGNS = 'http://www.w3.org/2000/svg';
  const PXH = d.pxh.split(',').map(Number), PAD = Number(d.pad);
  const FROM = Number(d.from), TO = Number(d.to), NOW = Number(d.now), TODAY = d.today;
  const days = d.days.split(',').map((s) => { const [date, start] = s.split(':'); return {date, start: Number(start)}; });
  days.forEach((day, i) => { day.end = i + 1 < days.length ? days[i + 1].start : TO; });
  let z = Number(d.z);
  // The day shown is the one at AT of the width: where "now" is when it
  // opens. Room before the first day and after now lets each reach it.
  const AT = Number(d.at);
  let lead = 0;
  const ux = (t) => PAD + (t - FROM) / 3600 * PXH[z]; // in the svg
  const x = (t) => lead + ux(t); // in the scrolled strip
  const tAt = (px) => FROM + (px - lead - PAD) / PXH[z] * 3600;
  const W = () => tl.clientWidth;
  const ref = () => tl.scrollLeft + AT * W();
  let total = 0;
  function measure() { // sets lead and total for the zoom level
    const w = W(), at = AT * w, first = days[0], end = ux(TO) + PAD;
    lead = Math.max(0, at - ux((first.start + first.end) / 2));
    total = Math.round(lead + end + Math.max(0, ux(NOW) + w - at - end));
  }
  function frame() {
    measure();
    svg.setAttribute('width', String(total));
    svg.setAttribute('viewBox', `${-lead} 0 ${total} ${svg.getAttribute('height')}`);
  }
  frame();
  const loaded = new Map(); // date → its svg, or 'loading'
  for (const el of svg.querySelectorAll(':scope > svg[data-day]')) loaded.set(el.dataset.day, el);
  let gen = 0; // bumped on a zoom change: older loads are dropped

  // Days in date order, so a later one paints over an earlier one's edge.
  function place(el) {
    const after = [...svg.children].find((o) => o.dataset.day && o.dataset.day > el.dataset.day);
    svg.insertBefore(el, after || null);
  }
  async function fetchDay(day, zz) {
    const r = await fetch(`/timeline?date=${day.date}&z=${zz}`, {cache: 'no-store'});
    if (!r.ok) throw new Error('HTTP ' + r.status);
    const tmp = document.createElementNS(SVGNS, 'svg');
    tmp.innerHTML = await r.text();
    return tmp.firstElementChild;
  }
  // Load the days within a screen of the view; drop those beyond four.
  function fill() {
    const sl = tl.scrollLeft, w = W();
    const [a, b] = [tAt(sl - w), tAt(sl + 2 * w)], [fa, fb] = [tAt(sl - 4 * w), tAt(sl + 5 * w)];
    for (const day of days) {
      const have = loaded.get(day.date);
      if (day.end > a && day.start < b) {
        if (have) continue;
        loaded.set(day.date, 'loading');
        const g = gen;
        fetchDay(day, z).then((el) => {
          if (g !== gen) return;
          loaded.set(day.date, el);
          place(el);
        }).catch(() => { if (g === gen) loaded.delete(day.date); });
      } else if (have instanceof Element && (day.end < fa || day.start > fb)) {
        have.remove();
        loaded.delete(day.date);
      }
    }
  }

  // What the log shows: the day at AT of the width or, at the week zoom,
  // the week it is in (keyed by its first day).
  const WZ = Number(d.weekZ);
  const dayAt = (t) => days.reduce((r, day) => (day.start <= t ? day : r), days[0]);
  const unit = (date) => {
    if (z !== WZ) return date;
    const i = days.findIndex((dd) => dd.date === date);
    return days[Math.max(0, i - (i % 7))].date;
  };
  const inView = () => unit(dayAt(tAt(ref())).date);
  function span(key) { // the time a day (or week) covers
    const i = days.findIndex((dd) => dd.date === key);
    if (i < 0) return null;
    const last = z === WZ ? days[Math.min(days.length - 1, i + 6)] : days[i];
    return {i, start: days[i].start, end: last.end, now: NOW >= days[i].start && NOW < last.end};
  }
  // Logs fetched, kept until the page reloads (on any change to the log).
  const logs = new Map();
  const getLog = (key, zz) => {
    const k = zz + ':' + key;
    if (!logs.has(k)) {
      logs.set(k, fetch('/log?date=' + key + (zz === WZ ? '&z=' + zz : ''), {cache: 'no-store'})
        .then((r) => { if (!r.ok) throw new Error('HTTP ' + r.status); return r.text(); })
        .catch((e) => { logs.delete(k); throw e; }));
    }
    return logs.get(k);
  };
  const near = (key, k) => { const s = span(key); const n = s && days[s.i + k * (z === WZ ? 7 : 1)]; return n && n.date; };
  // A bar under the day (or week) the log shows.
  const bar = document.createElementNS(SVGNS, 'rect');
  bar.setAttribute('class', 'on');
  bar.setAttribute('height', '3');
  bar.setAttribute('rx', '1.5');
  bar.setAttribute('y', String(Number(svg.getAttribute('height')) - 4));
  // With what's next (today): solid until now, dashed over the hours ahead.
  const ahead = document.createElementNS(SVGNS, 'line');
  ahead.setAttribute('class', 'on-next');
  ahead.setAttribute('y1', bar.getAttribute('y') * 1 + 1.5);
  ahead.setAttribute('y2', bar.getAttribute('y') * 1 + 1.5);
  function mark(key) {
    const s = span(key);
    if (!s) return;
    const a = ux(s.start) + 2, b = ux(s.now ? NOW : s.end) - 2;
    bar.setAttribute('x', String(a));
    bar.setAttribute('width', String(Math.max(0, b - a)));
    svg.appendChild(bar);
    if (s.now && z !== WZ) {
      ahead.setAttribute('x1', String(ux(NOW) + 3.5));
      ahead.setAttribute('x2', String(ux(TO) - 1.5));
      svg.appendChild(ahead);
    } else {
      ahead.remove();
    }
  }
  let shown = log ? log.dataset.day : TODAY, shownZ = z, seq = 0;
  mark(shown);
  async function show(key) {
    if (!log || (key === shown && z === shownZ)) return;
    const was = [shown, shownZ], my = ++seq, zz = z;
    shown = key;
    shownZ = zz;
    mark(key);
    try {
      const html = await getLog(key, zz);
      if (my !== seq) return;
      log.innerHTML = html;
      log.dataset.day = key;
      for (const el of document.querySelectorAll('.now-only')) el.hidden = !(key === TODAY && zz !== WZ);
      // The ones next to it, for scrolling on.
      for (const k of [-1, 1]) { const n = near(key, k); if (n) getLog(n, zz).catch(() => {}); }
    } catch (e) {
      if (my === seq) { [shown, shownZ] = was; mark(shown); }
    }
  }
  // The address follows when scrolling stops (Safari limits how often).
  function setUrl() {
    const s = span(shown);
    const url = s && s.now ? '/' : '/?day=' + shown;
    if (location.pathname + location.search !== url) try { history.replaceState(null, '', url); } catch (e) { /* too often */ }
  }
  const home = () => x(NOW) - AT * W();
  // While the timeline glides to a chosen day, the log doesn't follow the
  // days it passes; touching it again hands back control.
  let gliding = false;
  // With `after` (ms) the log changes at once and the strip glides later
  // (unless it was scrolled meanwhile, or another tap cancelled it).
  let later = null;
  function goTo(key, smooth, after = 0) {
    const s = span(key);
    if (!s) return;
    clearTimeout(later);
    gliding = smooth;
    const left = s.now ? home() : x((s.start + s.end) / 2) - AT * W();
    const from = tl.scrollLeft;
    const glide = () => {
      if (tl.scrollLeft !== from) return;
      gliding = smooth;
      tl.scrollTo({left, behavior: smooth ? 'smooth' : 'auto'});
    };
    if (after > 0) later = setTimeout(glide, after);
    else glide();
    show(key).then(setUrl);
  }
  // The links to other days (in the log, or over what's next) scroll the
  // timeline there; a day in the week's list zooms in on it (data-zoom).
  if (log) {
    document.addEventListener('click', (e) => {
      const a = e.target.closest('a[data-day]');
      if (!a || e.metaKey || e.ctrlKey || e.shiftKey) return;
      e.preventDefault();
      const day = days.find((dd) => dd.date === a.dataset.day);
      if (a.dataset.zoom && day && z === WZ) {
        touched = true;
        zoomTo(Number(a.dataset.zoom), {sx: AT * W(), t: day.date === TODAY ? NOW : (day.start + day.end) / 2});
        return;
      }
      goTo(a.dataset.day, true);
    });
  }

  // A tap on another day in the timeline goes there too (a swipe gives no
  // click); a second tap soon after on the same day or week (what is under
  // the pointer then) zooms in one level on it.
  let lastTap = null;
  tl.addEventListener('click', (e) => {
    const key = unit(dayAt(tAt(tl.scrollLeft + e.clientX - tl.getBoundingClientRect().left)).date);
    const double = lastTap && e.timeStamp - lastTap.t < 350 && lastTap.key === key;
    lastTap = double ? null : {t: e.timeStamp, key};
    if (double && z > 0) {
      clearTimeout(later);
      const s = span(key);
      if (!s) return;
      touched = true;
      zoomTo(z - 1, {sx: AT * W(), t: s.now ? NOW : (s.start + s.end) / 2});
      return;
    }
    // The log at once; the strip glides a moment later, so a second tap
    // still finds the same day or week under the pointer.
    if (key !== shown || z !== shownZ) goTo(key, true, z > 0 ? 300 : 0);
  });

  // Where to open.
  let saved = null;
  try {
    const s = JSON.parse(sessionStorage.getItem('tl3') || 'null');
    if (s && Date.now() - s.t < 3 * 60 * 1000 && s.url === location.pathname + location.search) saved = s;
  } catch (e) { /* no storage */ }
  if (saved) tl.scrollLeft = x(saved.c) - AT * W();
  else if (d.focus) tl.scrollLeft = x(Number(d.focus)) - AT * W();
  else tl.scrollLeft = home();
  const save = () => {
    try { sessionStorage.setItem('tl3', JSON.stringify({t: Date.now(), c: tAt(ref()), url: location.pathname + location.search})); } catch (e) { /* no storage */ }
  };
  let touched = false;
  for (const ev of ['touchstart', 'pointerdown', 'wheel']) tl.addEventListener(ev, () => { touched = true; gliding = false; }, {passive: true});
  addEventListener('pagehide', () => { if (touched) save(); });
  // Scrolling has stopped (a glide included): keep the place and address.
  function settled() {
    gliding = false;
    if (!touched) return;
    save();
    setUrl();
  }
  // scrollend where there is one; else a quiet 250 ms (older Safari).
  const hasScrollend = 'onscrollend' in tl;
  if (hasScrollend) tl.addEventListener('scrollend', settled);
  let busy = false, idle;
  tl.addEventListener('scroll', () => {
    if (!busy) {
      busy = true;
      requestAnimationFrame(() => {
        busy = false;
        fill();
        if (touched && !gliding) show(inView());
      });
    }
    if (!hasScrollend) {
      clearTimeout(idle);
      idle = setTimeout(settled, 250);
    }
  }, {passive: true});
  fill();
  addEventListener('resize', () => {
    const t = tAt(ref());
    frame();
    tl.scrollLeft = x(t) - AT * W();
  });

  // Zoom: while pinching, the strip is stretched; on letting go, the
  // nearest level is loaded, keeping the time under the fingers in place.
  const clamp = (s) => Math.min(PXH[0] * 1.5 / PXH[z], Math.max(PXH[PXH.length - 1] * 0.6 / PXH[z], s));
  function preview(p) {
    svg.style.transformOrigin = `${p.ax}px 0`;
    svg.style.transform = `scaleX(${p.s})`;
  }
  const unstretch = () => { svg.style.transform = ''; };
  function level(s) {
    const want = PXH[z] * s;
    let best = z;
    PXH.forEach((p, i) => { if (Math.abs(Math.log(p / want)) < Math.abs(Math.log(PXH[best] / want))) best = i; });
    if (best === z && s > 1.25 && z > 0) best = z - 1;
    if (best === z && s < 0.8 && z < PXH.length - 1) best = z + 1;
    return best;
  }
  function commit(p) {
    const nz = level(p.s);
    if (nz === z) { unstretch(); return; }
    zoomTo(nz, p);
  }
  async function zoomTo(nz, p) {
    const g = ++gen;
    z = nz;
    measure();
    try { document.cookie = `tlz2=${z}; path=/; max-age=31536000; samesite=lax`; } catch (e) { /* none */ }
    const left = x(p.t) - p.sx, w = W();
    const [a, b] = [tAt(left - w), tAt(left + 2 * w)];
    const need = days.filter((day) => day.end > a && day.start < b);
    const els = await Promise.all(need.map((day) => fetchDay(day, z).catch(() => null)));
    if (g !== gen) return;
    loaded.clear();
    for (const el of [...svg.querySelectorAll(':scope > svg')]) el.remove();
    frame();
    unstretch();
    els.forEach((el, i) => { if (el) { loaded.set(need[i].date, el); place(el); } });
    mark(shown);
    tl.scrollLeft = left;
    fill();
    save();
    buttons();
    show(inView()).then(setUrl);
  }
  // Buttons, for those without pinch (shown with a mouse or trackpad).
  const zb = document.querySelectorAll('.tl-zoom button');
  function buttons() {
    for (const b of zb) b.disabled = Number(b.dataset.zoom) > 0 ? z === 0 : z === PXH.length - 1;
  }
  for (const b of zb) {
    b.addEventListener('click', () => {
      const nz = z - Number(b.dataset.zoom);
      if (nz < 0 || nz >= PXH.length) return;
      touched = true;
      zoomTo(nz, {sx: AT * W(), t: tAt(ref())});
    });
  }
  buttons();
  const start = (sx) => ({sx, ax: tl.scrollLeft + sx, t: tAt(tl.scrollLeft + sx), s: 1});
  const left0 = () => tl.getBoundingClientRect().left;
  let pinch = null;
  const fingers = (e) => Math.hypot(e.touches[0].clientX - e.touches[1].clientX, e.touches[0].clientY - e.touches[1].clientY);
  tl.addEventListener('touchstart', (e) => {
    if (e.touches.length !== 2) return;
    pinch = start((e.touches[0].clientX + e.touches[1].clientX) / 2 - left0());
    pinch.d = fingers(e);
  }, {passive: true});
  tl.addEventListener('touchmove', (e) => {
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    pinch.s = clamp(fingers(e) / pinch.d);
    preview(pinch);
  }, {passive: false});
  const end = () => { if (pinch) { const p = pinch; pinch = null; commit(p); } };
  tl.addEventListener('touchend', end);
  tl.addEventListener('touchcancel', end);
  // Safari: no page zoom on the strip; on a Mac, its trackpad pinch.
  const touch = 'ontouchstart' in window;
  let gest = null;
  tl.addEventListener('gesturestart', (e) => { e.preventDefault(); if (!touch) gest = start(e.clientX - left0()); });
  tl.addEventListener('gesturechange', (e) => { e.preventDefault(); if (gest) { gest.s = clamp(e.scale); preview(gest); } });
  tl.addEventListener('gestureend', (e) => { e.preventDefault(); if (gest) { const p = gest; gest = null; commit(p); } });
  // Other browsers: a trackpad pinch is a wheel with ctrl.
  let wheel = null, wt;
  tl.addEventListener('wheel', (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    if (!wheel) wheel = start(e.clientX - left0());
    wheel.s = clamp(wheel.s * Math.exp(-e.deltaY / 100));
    preview(wheel);
    clearTimeout(wt);
    wt = setTimeout(() => { const p = wheel; wheel = null; commit(p); }, 250);
  }, {passive: false});
})();

// Charts: view as a user or as a viewer (a parent's preview).
if ($('viewas')) {
  $('viewas').onchange = (e) => { location.href = e.target.value === 'viewer' ? '/charts?as=viewer' : '/charts'; };
}

// Charts (/charts): drawn from /api/charts (since birth). The charts share
// one time axis: they scroll sideways together, starting at today, and zoom
// together with − and + on any of them (remembered on the device); zoomed
// out far, bars are per week or month. Each chart's vertical scale fits what
// is in view once scrolling stops.
// Tapping a bar, day or weighing (hovering with a mouse) marks it in every
// chart, with each chart's numbers for it underneath.
let liveRefresh = null; // set by a page that refetches instead of reloading
if ($('charts')) (() => {
  const root = $('charts');
  const STRIPES = '<defs><pattern id="wet-dirty" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="6" height="6" fill="var(--wet)"/><rect width="3" height="6" fill="var(--dirty)"/></pattern></defs>';
  const TEMP = [36.5, 37.5]; // the usual range for a newborn, °C
  const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  const MONTH = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
  const DOW = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const ZOOMS = [7, 14, 31, 91, 182, 365, 730, 1461]; // days in view
  const AXIS = 40, BOTTOM = 18; // the fixed scale on the left; the date labels
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
  const f = (v) => v.toFixed(1);
  const num = (v) => Number.isInteger(v) ? String(v) : v.toFixed(1);
  const pad2 = (n) => String(n).padStart(2, '0');
  // Dates are 'YYYY-MM-DD' strings; calendar sums on them use UTC. Moments
  // are Unix seconds, shown in the log's time zone (data.tz), not the phone's.
  const cal = (d) => new Date(d + 'T00:00:00Z');
  const iso = (t) => t.toISOString().slice(0, 10);
  const toDay = (d, n) => { const t = cal(d); t.setUTCDate(t.getUTCDate() + n); return iso(t); };
  const longDay = (d) => { const t = cal(d); return `${DOW[t.getUTCDay()]} ${t.getUTCDate()} ${MON[t.getUTCMonth()]}`; };
  let zone = null;
  function wall(ts) { // a moment's date and time there
    zone ||= new Intl.DateTimeFormat('en-GB', {timeZone: data.tz || undefined, hourCycle: 'h23',
      year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit'});
    const p = {};
    for (const {type, value} of zone.formatToParts(ts * 1000)) p[type] = value;
    return {date: `${p.year}-${p.month}-${p.day}`, time: `${p.hour}:${p.minute}`};
  }
  const dateOf = (ts) => wall(ts).date;
  const hm = (ts) => wall(ts).time;
  const starts = new Map();
  function start(d) { // midnight there, as a moment
    if (!starts.has(d)) {
      const utc = cal(d).getTime() / 1000;
      const ahead = (ts) => { const w = wall(ts); return Date.parse(`${w.date}T${w.time}Z`) / 1000 - ts; };
      // Again at the result: the clock may change between the two.
      starts.set(d, utc - ahead(utc - ahead(utc)));
    }
    return starts.get(d);
  }
  const next = (d) => start(toDay(d, 1));
  const hours = (min) => `${Math.floor(min / 60)}h${pad2(Math.round(min % 60))}`;
  const signed = (v, d = 0) => (v > 0 ? '+' : v < 0 ? '−' : '') + Math.abs(v).toFixed(d);
  const inSel = (d, s) => s && d >= s.a && d <= s.b;
  const bucketFor = (z) => z <= 62 ? 'day' : z <= 434 ? 'week' : 'month';
  // A round step for about n grid lines up to max (1, 2, 2.5 or 5 × 10^k).
  function gridStep(max, n, min = 1) {
    const raw = Math.max(max / n, 1e-9), mag = 10 ** Math.floor(Math.log10(raw));
    return Math.max(min, [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw));
  }
  const textW = (s) => s.length * 5.8; // about, for the 11px labels
  const swatch = (c) => `<svg class="swatch" width="11" height="11">${STRIPES}<rect width="11" height="11" fill="${c}"/></svg>`;
  const todayMarker = (x, h) => `<line x1="${f(x)}" x2="${f(x)}" y1="8" y2="${h}" class="chart-today"/><text x="${f(x - 4)}" y="18" text-anchor="end" class="chart-today-l">today</text>`;

  let data = null; // the day data; per bucket in `cache`
  const cache = {}; // per bucket: the data, or 'loading'
  const got = (b) => cache[b] && cache[b] !== 'loading' ? cache[b] : null;
  let pinned = null, hover = null; // {a, b}: the first and last date picked; at: a weighing
  let charts = [];

  // Date labels for the whole span, spaced for z days in view.
  function dateTicks(t0, t1, z) {
    const out = [];
    if (z <= 45) {
      const step = z <= 10 ? 1 : z <= 20 ? 2 : 7;
      let i = 0;
      for (let d = dateOf(t0 + 3600); start(d) < t1; d = toDay(d, 1), i++) {
        const t = cal(d);
        if (step === 7 ? t.getUTCDay() === 1 : i % step === 0) out.push([(start(d) + next(d)) / 2, `${t.getUTCDate()}/${t.getUTCMonth() + 1}`]);
      }
    } else {
      const every = z > 400 ? 3 : z > 200 ? 2 : 1;
      const t = cal(dateOf(t0 + 3600));
      t.setUTCDate(1);
      for (;;) {
        t.setUTCMonth(t.getUTCMonth() + 1);
        const ts = start(iso(t));
        if (ts >= t1) break;
        if (t.getUTCMonth() % every === 0) out.push([ts, t.getUTCMonth() === 0 ? `Jan '${String(t.getUTCFullYear()).slice(2)}` : MON[t.getUTCMonth()]]);
      }
    }
    return out;
  }
  // Age labels (days, weeks or months since birth), spaced for z days in view.
  function ageTicks(t0, t1, z) {
    const out = [], b = data.birth, a1 = (t1 - b) / 86400;
    if (z <= 24) {
      const step = z <= 10 ? 1 : z <= 16 ? 2 : 3;
      for (let d = 0; d <= a1; d += step) out.push([b + d * 86400, d ? `day ${d}` : 'birth']);
    } else if (z <= 100) {
      for (let k = 0; k * 7 <= a1; k++) out.push([b + k * 7 * 86400, k ? `${k}w` : 'birth']);
    } else {
      const month = 365.25 / 12, every = z > 400 ? 3 : z > 200 ? 2 : 1;
      for (let m = 0; m * month <= a1; m += every) out.push([b + m * month * 86400, m ? `${m}m` : 'birth']);
    }
    return out.filter(([t]) => t >= t0);
  }

  // The period's name, and how its numbers are meant.
  function periodName(p, bucket) {
    if (bucket === 'day') return longDay(p.date);
    if (bucket === 'week') return `Week of ${longDay(p.date)}`;
    const t = cal(p.date);
    return `${MONTH[t.getUTCMonth()]} ${t.getUTCFullYear()}`;
  }
  function periodNote(p, bucket) {
    if (bucket === 'day') return p.partial ? ' so far' : '';
    return ` a day, over ${p.days} day${p.days === 1 ? '' : 's'}${p.partial ? ' (not complete)' : ''}`;
  }
  const span = () => [start(data.from), next(data.to)];
  const overlaps = (p, v0, v1) => next(p.until || p.date) > v0 && start(p.date) < v1;

  // Stacked bars per period, with a band behind them (the target) and the
  // expected total by midnight for today.
  function bars({key, title, series, unit = '', band = false, projection = null, note = '', info}) {
    const H = 150 + BOTTOM, top = 10, bottom = H - BOTTOM;
    const total = (p) => series.reduce((a, s) => a + (s.v(p) || 0), 0);
    const periods = (z) => (got(bucketFor(z)) || data).periods;
    const bucketOf = (z) => got(bucketFor(z)) ? bucketFor(z) : 'day';
    const proj = (p) => projection && p.partial && p === data.periods[data.periods.length - 1] ? projection : null;
    return {
      key, title, H, domain: span, ticks: dateTicks,
      bucket: (z) => bucketFor(z),
      fit(v0, v1, z) {
        const vis = periods(z).filter((p) => overlaps(p, v0, v1));
        const max0 = Math.max(1, ...vis.map((p) => Math.max(total(p), band && p.target_ml ? p.target_ml[1] : 0, proj(p) || 0)));
        const step = gridStep(max0, 4), max = Math.ceil(max0 / step) * step;
        const y = (v) => bottom - v / max * (bottom - top);
        const grid = [];
        for (let v = 0; v <= max + 1e-9; v += step) grid.push([y(v), num(v), v === 0]);
        return {y, grid, key: `${max}`};
      },
      draw({x, fit, z, W}) {
        const ps = periods(z), y = fit.y;
        let s = '', hits = '';
        const ends = (p) => [x(start(p.date)), x(next(p.until || p.date))];
        if (band) {
          const runs = [[]];
          for (const p of ps) {
            const [a, b] = ends(p);
            if (p.target_ml) runs[runs.length - 1].push([a, b, p.target_ml[0], p.target_ml[1]]);
            else if (runs[runs.length - 1].length) runs.push([]);
          }
          for (const run of runs.filter((r) => r.length)) {
            const mid = (q) => (q[0] + q[1]) / 2, a = run[0], b = run[run.length - 1];
            const pts = [[a[0] + (a[1] - a[0]) * 0.05, a[3]], ...run.map((q) => [mid(q), q[3]]), [b[1] - (b[1] - b[0]) * 0.05, b[3]],
              [b[1] - (b[1] - b[0]) * 0.05, b[2]], ...run.slice().reverse().map((q) => [mid(q), q[2]]), [a[0] + (a[1] - a[0]) * 0.05, a[2]]];
            s += `<polygon points="${pts.map(([px, v]) => `${f(px)},${f(y(v))}`).join(' ')}" class="band"/>`;
          }
        }
        for (const p of ps) {
          const [a, b] = ends(p), w = (b - a) * 0.7, bx = a + (b - a) * 0.15;
          let t = bottom;
          for (const se of series) {
            const bh = bottom - y(se.v(p) || 0);
            t -= bh;
            if (bh > 0) s += `<rect x="${f(bx)}" y="${f(t)}" width="${f(w)}" height="${f(bh)}" fill="${se.color}"/>`;
          }
          const pr = proj(p);
          if (pr && pr > total(p)) {
            const py = y(pr);
            s += `<rect x="${f(bx)}" y="${f(py)}" width="${f(w)}" height="${f(t - py)}" fill="none" stroke="currentColor" stroke-opacity=".55" stroke-dasharray="3 3"/>`;
            const label = `~${Math.round(pr)}`, end = bx + w / 2 + textW(label) / 2 > W; // today's is at the right edge
            s += `<text x="${f(end ? W : bx + w / 2)}" y="${f(Math.max(py - 3, 9))}" text-anchor="${end ? 'end' : 'middle'}">${label}</text>`;
          }
          hits += `<rect class="hit" data-a="${p.date}" data-b="${p.until || p.date}" x="${f(a)}" y="0" width="${f(b - a)}" height="${bottom}" fill="transparent"/>`;
        }
        return {under: s, over: hits};
      },
      overlay: () => unit ? `<text x="4" y="9" opacity=".7">${unit}</text>` : '',
      legend: series.map((se) => `${swatch(se.color)} ${esc(se.name)} `).join(''),
      about: [projection ? "Dashed box: expected by midnight at the last 24 hours' rate." : '', note].filter(Boolean).join(' '),
      info(sel, z) {
        const p = periods(z).find((q) => sel.a >= q.date && sel.a <= (q.until || q.date));
        return p ? `${periodName(p, bucketOf(z))}: ${info(p, proj(p))}${periodNote(p, bucketOf(z))}` : '';
      },
    };
  }

  function tempChart() {
    const ts = data.temps;
    if (!ts.length) return null;
    const H = 170, bottom = H - BOTTOM, top = 8;
    return {
      key: 'temp', title: '🌡️ Temperature', H, domain: span, ticks: dateTicks, dayHits: true,
      fit(v0, v1) {
        const vis = ts.filter(([t]) => t >= v0 && t < v1);
        let [lo, hi] = vis.reduce(([a, b], [, v]) => [Math.min(a, v - 0.2), Math.max(b, v + 0.2)], [TEMP[0] - 0.5, TEMP[1] + 0.5]);
        lo = Math.floor(lo * 2) / 2; hi = Math.ceil(hi * 2) / 2;
        const y = (v) => top + (hi - v) / (hi - lo) * (bottom - top);
        const grid = [];
        for (let v = lo; v <= hi + 1e-9; v += 0.5) grid.push([y(v), `${v.toFixed(1)}°`]);
        return {y, grid, key: `${lo},${hi}`};
      },
      draw({x, fit, W}) {
        const y = fit.y;
        let s = `<rect x="0" y="${f(y(TEMP[1]))}" width="${f(W)}" height="${f(y(TEMP[0]) - y(TEMP[1]))}" fill="var(--milk)" fill-opacity=".12"/>`;
        s += `<polyline points="${ts.map(([t, v]) => `${f(x(t))},${f(y(v))}`).join(' ')}" fill="none" stroke="var(--mut)" stroke-opacity=".5" stroke-width="1.5"/>`;
        let over = '';
        for (const [t, v] of ts) {
          const out = v < TEMP[0] || v > TEMP[1];
          over += `<circle cx="${f(x(t))}" cy="${f(y(v))}" r="3.5" fill="${out ? 'var(--red)' : 'var(--milk)'}"><title>${dateOf(t)} ${hm(t)} ${v.toFixed(1)} °C</title></circle>`;
        }
        return {under: s, over};
      },
      legend: 'Red: outside the usual range. A reference, not a diagnosis.',
      about: `Band: the usual range for a newborn, ${TEMP[0].toFixed(1)}–${TEMP[1].toFixed(1)} °C.`,
      info(sel) {
        const r = ts.filter(([t]) => inSel(dateOf(t), sel));
        if (!r.length) return '';
        const shown = r.slice(-6).map(([t, v]) => `${v.toFixed(1)} °C ${sel.a === sel.b ? 'at ' + hm(t) : 'on ' + longDay(dateOf(t))}`);
        return (r.length > 6 ? '… ' : '') + shown.join(', ');
      },
    };
  }

  // The weighings (with birth), each with what changed since the one before.
  function weighings() {
    const out = [];
    if (data.birth && data.birth_weight_g) out.push({at: data.birth, g: data.birth_weight_g, birth: true, change: 0});
    for (const w of data.weights) if (!data.birth || w.at > data.birth) out.push(w);
    return out;
  }
  // What the growth chart compares with: TNO's Dutch reference unless the WHO's
  // was picked (on this device); whichever there is when only one is.
  const GROWTH_REFS = {
    tno: {label: 'TNO', about: 'Dutch children, breast- and formula-fed: TNO weight-for-age, Fifth Dutch Growth Study (2009). It starts at 1 week for girls and 2 weeks for boys.'},
    who: {label: 'WHO', about: 'WHO weight-for-age: how breast-fed children in good conditions grow, in six countries.'},
  };
  const growthRefs = () => Object.keys(GROWTH_REFS).filter((k) => data[k]);
  function growthRef() {
    const have = growthRefs(), want = localStorage.getItem('growthRef');
    return have.includes(want) ? want : have[0];
  }
  function weighingText(ws, i) {
    const w = ws[i], prev = ws[i - 1];
    let s = `${longDay(dateOf(w.at))} ${hm(w.at)}: ${w.g} g`;
    if (w.birth) return s + ' (birth weight)';
    const ref = growthRef();
    if (ref && w[ref]) s += ` · ${w[ref]} (${GROWTH_REFS[ref].label})`;
    if (prev) {
      const days = (w.at - prev.at) / 86400, dg = w.g - prev.g;
      s += ` · ${signed(dg)} g since ${prev.birth ? 'birth' : longDay(dateOf(prev.at))}`;
      if (days >= 0.9) s += ` (${signed(dg / days)} g a day)`;
    }
    return s;
  }
  const picked = (w, sel) => sel.at ? w.at === sel.at : inSel(dateOf(w.at), sel);
  // A weighing's dot: picked on its own (its day elsewhere).
  const dot = (cx, cy, w, title) => `<circle class="hit${w.birth ? '' : ' w'}" data-a="${dateOf(w.at)}" data-b="${dateOf(w.at)}" data-at="${w.at}" cx="${f(cx)}" cy="${f(cy)}" r="4" fill="var(--red)"><title>${esc(title)}</title></circle>`;
  // The values of a line in view (and the points either side of it).
  function nearView(pts, v0, v1) {
    const i = pts.findIndex((p) => p[0] >= v0), j = pts.findLastIndex((p) => p[0] < v1);
    const lo = i < 0 ? pts.length - 1 : Math.max(0, i - 1), hi = j < 0 ? 0 : Math.min(pts.length - 1, j + 1);
    return pts.slice(Math.min(lo, hi), Math.max(lo, hi) + 1);
  }

  function growthChart() {
    if (!data.birth) return null;
    const ws = weighings();
    if (!ws.length) return null;
    const b = data.birth, pts = ws.map((w) => [w.at, w.g]);
    const refs = growthRefs(), ref = growthRef(), lines = data[ref];
    const curve = (k) => lines ? lines.ages.map((d, j) => [b + d * 86400, lines.grams[k][j]]).filter((p) => p[1] != null) : [];
    const [p3, p15, p50, p85, p97] = [0, 1, 2, 3, 4].map(curve);
    const H = 200, bottom = H - BOTTOM, top = 8;
    return {
      key: 'growth', title: '⚖️ Growth', H,
      choice: refs.length > 1 ? {value: ref, label: 'Compare with', options: refs.map((k) => [k, GROWTH_REFS[k].label])} : null,
      ticks: ageTicks, dayHits: true,
      domain: span,
      fit(v0, v1) {
        const ys = [...nearView(pts, v0, v1), ...p3.filter(([t]) => t >= v0 - 86400 && t <= v1 + 86400), ...p97.filter(([t]) => t >= v0 - 86400 && t <= v1 + 86400)].map((p) => p[1]);
        const range = Math.max(...ys) - Math.min(...ys), pad = Math.max(range * 0.08, 50);
        const step = gridStep(range + 2 * pad, 4, 50);
        const lo = Math.floor((Math.min(...ys) - pad) / step) * step, hi = Math.ceil((Math.max(...ys) + pad) / step) * step;
        const y = (g) => top + (hi - g) / (hi - lo) * (bottom - top);
        const grid = [];
        for (let g = lo; g <= hi + 1e-9; g += step) grid.push([y(g), `${(g / 1000).toFixed(step >= 1000 ? 0 : step >= 100 ? 1 : 2)} kg`]);
        return {y, grid, key: `${lo},${hi}`};
      },
      draw({x, fit}) {
        const y = fit.y, line = (c) => c.map(([t, g]) => `${f(x(t))},${f(y(g))}`).join(' ');
        let s = '';
        if (p50.length) {
          s += `<polygon points="${line([...p3, ...p97.slice().reverse()])}" fill="var(--milk)" fill-opacity=".10"/><polygon points="${line([...p15, ...p85.slice().reverse()])}" fill="var(--milk)" fill-opacity=".14"/>`;
          s += `<polyline points="${line(p50)}" fill="none" stroke="var(--milk)" stroke-opacity=".6" stroke-dasharray="4 4"/>`;
        }
        if (data.now - pts[pts.length - 1][0] >= 86400) s += todayMarker(x(data.now), bottom);
        s += `<polyline points="${line(pts)}" fill="none" stroke="var(--red)" stroke-width="2"/>`;
        return {under: s, over: ws.map((w, i) => dot(x(w.at), y(w.g), w, weighingText(ws, i))).join('')};
      },
      about: lines ? `Bands: P3–P97 and P15–P85; dashed: median. ${GROWTH_REFS[ref].about}` : '',
      legend: lines ? 'Red: her weighings. A reference, not a diagnosis.'
        : 'To compare with the TNO or WHO growth charts, set <code>sex</code> in the config and put their weight-for-age tables on the server (see data/README.md).',
      info: (sel) => ws.map((w, i) => i).filter((i) => picked(ws[i], sel)).slice(-3).map((i) => weighingText(ws, i)).join('; '),
    };
  }

  function changeChart() {
    const c = data.change;
    if (!c || !data.birth) return null;
    const b = data.birth, ws = weighings(), n = c.percentiles.length;
    const end = b + Math.min(c.span, Math.max((data.now - b) / 86400 + 2, 14)) * 86400;
    const pts = ws.map((w) => [w.at, w.change || 0]).filter(([t]) => t <= b + c.span * 86400);
    const col = (k) => c.ages.map((d, j) => [b + d * 86400, c.percent[k][j]]);
    const H = 200, bottom = H - BOTTOM, top = 8;
    return {
      key: 'change', title: '📉 Weight change since birth', H, ticks: ageTicks, dayHits: true,
      domain: () => [start(data.from), end],
      fit(v0, v1) {
        const ys = [...nearView(pts, v0, v1).map((p) => p[1]),
          ...c.ages.flatMap((d, j) => { const t = b + d * 86400; return t >= v0 - 21600 && t <= v1 + 21600 ? c.percent.map((r) => r[j]) : []; })];
        const lo = Math.floor(Math.min(0, ...ys) - 1), hi = Math.ceil(Math.max(...ys) + 1);
        const step = hi - lo > 20 ? 5 : 2;
        const y = (v) => top + (hi - v) / (hi - lo) * (bottom - top);
        const grid = [];
        for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) grid.push([y(v), `${v > 0 ? '+' : ''}${v}%`, v === 0]);
        return {y, grid, key: `${lo},${hi}`};
      },
      draw({x, fit}) {
        const y = fit.y, line = (p) => p.map(([t, v]) => `${f(x(t))},${f(y(v))}`).join(' ');
        let s = '';
        if (n >= 7) {
          s += `<polygon points="${line([...col(0), ...col(n - 1).reverse()])}" fill="var(--wet)" fill-opacity=".10"/><polygon points="${line([...col(2), ...col(n - 3).reverse()])}" fill="var(--wet)" fill-opacity=".14"/>`;
        }
        const mid = c.percentiles.includes(50) ? c.percentiles.indexOf(50) : Math.floor(n / 2);
        s += `<polyline points="${line(col(mid))}" fill="none" stroke="var(--wet)" stroke-opacity=".7" stroke-dasharray="4 4"/>`;
        if (data.now < end && (!pts.length || data.now - pts[pts.length - 1][0] >= 86400)) s += todayMarker(x(data.now), bottom);
        s += `<polyline points="${line(pts)}" fill="none" stroke="var(--red)" stroke-width="2"/>`;
        const over = ws.map((w, i) => (!w.birth && pts[i]) ? dot(x(w.at), y(w.change), w, `day ${f((w.at - b) / 86400)}: ${signed(w.change, 1)}%${w.change_p ? ' · ' + w.change_p : ''}`) : '').join('');
        return {under: s, over};
      },
      legend: 'Red: her weighings. A reference, not a diagnosis.',
      about: `${n >= 7 ? `Bands: P${c.percentiles[0]}–P${c.percentiles[n - 1]} and P${c.percentiles[2]}–P${c.percentiles[n - 3]}, dashed` : 'Dashed'}: median, for newborns after ${esc(c.delivery)} (Paul et al., Pediatrics 2016, all feeding types; read from the published figure, so approximate, especially in the first two days).`,
      info: (sel) => ws.filter((w) => !w.birth && picked(w, sel) && w.at <= b + c.span * 86400)
        .slice(-3).map((w) => `${longDay(dateOf(w.at))}: ${signed(w.change, 1)}% since birth${w.change_p ? ' · ' + w.change_p : ''}`).join('; '),
    };
  }

  function perKgChart() {
    const pk = data.per_kg;
    if (!pk || pk.days.every((d) => d.intake == null && d.growth == null)) return null;
    const days = pk.days, fit0 = pk.fit;
    const topH = 120, gap = 24, botH = 80, H = topH + gap + botH + BOTTOM, y0 = topH + gap;
    const mid = (d) => (start(d.date) + next(d.date)) / 2;
    return {
      key: 'perkg', title: '⚖️🍼 Per kg', H, domain: span, ticks: dateTicks, dayHits: true,
      fit(v0, v1) {
        const vis = days.filter((d) => mid(d) >= v0 && mid(d) < v1);
        const nice = (v, step) => Math.max(Math.ceil(v / step) * step, step);
        const imax = nice(Math.max(0, ...vis.map((d) => d.intake || 0), fit0.baseline || 0) * 1.05, 50);
        const yi = (v) => 8 + (imax - v) / imax * (topH - 8);
        const gs = vis.map((d) => d.growth).filter((g) => g != null);
        const glo = -nice(-Math.min(0, ...gs), 10), ghi = nice(Math.max(0, ...gs), 10);
        const yg = (v) => y0 + (ghi - v) / (ghi - glo) * botH;
        const grid = [];
        for (let v = 0; v <= imax; v += imax > 200 ? 100 : 50) grid.push([yi(v), `${v}`]);
        const gstep = ghi - glo > 60 ? 20 : 10;
        for (let v = glo; v <= ghi + 1e-9; v += gstep) grid.push([yg(v), v ? signed(v) : '0', v === 0]);
        return {yi, yg, grid, key: `${imax},${glo},${ghi}`};
      },
      draw({x, fit, W}) {
        const {yi, yg} = fit;
        let s = '';
        const first = days.find((d) => d.day_of_life >= pk.fit_from_day);
        const fx = first ? x(start(first.date)) : x(next(days[days.length - 1].date));
        if (fx > 0) s += `<rect x="0" y="0" width="${f(fx)}" height="${topH}" fill="currentColor" fill-opacity=".04"/><text x="${f(fx - 4)}" y="${topH - 4}" text-anchor="end" opacity=".55">first week</text>`;
        if (fit0.baseline != null) s += `<line x1="0" x2="${f(W)}" y1="${f(yi(fit0.baseline))}" y2="${f(yi(fit0.baseline))}" stroke="var(--milk)" stroke-opacity=".7" stroke-dasharray="5 4"/>`;
        s += `<polyline points="${days.filter((d) => d.intake != null).map((d) => `${f(x(mid(d)))},${f(yi(d.intake))}`).join(' ')}" fill="none" stroke="var(--milk)" stroke-width="2"/>`;
        const bw = x(86400) - x(0);
        for (const d of days) {
          if (d.intake != null) s += `<circle cx="${f(x(mid(d)))}" cy="${f(yi(d.intake))}" r="3.5"${d.breast ? ' class="hollow"' : ' fill="var(--milk)"'} stroke="var(--milk)" stroke-width="1.5"/>`;
          if (d.growth != null) {
            const a = yg(Math.max(d.growth, 0)), z = yg(Math.min(d.growth, 0));
            s += `<rect x="${f(x(mid(d)) - bw * 0.3)}" y="${f(a)}" width="${f(bw * 0.6)}" height="${f(Math.max(z - a, 0.5))}" fill="${d.growth >= 0 ? 'var(--milk)' : 'var(--red)'}" fill-opacity=".8"/>`;
          }
        }
        return {under: s, over: ''};
      },
      overlay: () => `<text x="4" y="16" opacity=".7">bottle ml per kg per day</text><text x="4" y="${y0 - 6}" opacity=".7">grams gained per kg per day</text>`,
      legend: 'Hollow: also at the breast (not measured).',
      about: `Per full day; weights interpolated between weighings. ${fit0.baseline != null
        ? `Baseline (dashed): ~${fit0.baseline} ml/kg a day at zero growth, plus ~${fit0.cost} ml per gram gained (${fit0.days} days).`
        : `No baseline yet: ${esc(fit0.error)}.`}`,
      info(sel) {
        const is = days.filter((d) => inSel(d.date, sel));
        if (!is.length) return '';
        const one = (d) => [d.intake != null ? `${d.intake} ml/kg${d.breast ? ' (and at the breast)' : ''}` : null,
          d.growth != null ? `${signed(d.growth, 1)} g/kg gained` : null].filter(Boolean).join(' · ');
        if (is.length === 1) return `${longDay(is[0].date)} (day ${is[0].day_of_life}): ${one(is[0]) || 'nothing logged'}`;
        const avg = (k) => { const v = is.map((d) => d[k]).filter((x) => x != null); return v.length ? v.reduce((a, c) => a + c, 0) / v.length : null; };
        const it = avg('intake'), gr = avg('growth');
        return [it != null ? `${Math.round(it)} ml/kg` : null, gr != null ? `${signed(gr, 1)} g/kg gained` : null].filter(Boolean).join(' · ') + ' a day on average';
      },
    };
  }

  function specs() {
    const pr = data.projection || {};
    return [
      changeChart(), growthChart(), perKgChart(), tempChart(),
      bars({
        key: 'bottle', title: 'Bottle per day', unit: 'ml', band: true, projection: pr.total_ml,
        series: [{name: 'breast milk', color: 'var(--milk)', v: (p) => p.breastmilk_ml}, {name: 'formula', color: 'var(--formula)', v: (p) => p.formula_ml}],
        note: 'Band: the daily target, 150–180 ml/kg (at most 960 ml), until 6 months; in the first days the build-up, 10–20 ml per feed on day 1, 20–30 on day 2 and so on, for the planned number of feeds.',
        info: (p, proj) => `${num(p.total_ml)} ml (${num(p.breastmilk_ml)} breast milk, ${num(p.formula_ml)} formula)` +
          (p.target_ml ? `, target ${p.target_ml[0]}–${p.target_ml[1]}` : '') + (proj ? `, ~${Math.round(proj)} by midnight` : ''),
      }),
      bars({
        key: 'breast', title: 'Breast per day', unit: 'min', projection: pr.breast_min,
        series: [{name: 'left', color: 'var(--left)', v: (p) => p.breast_left_min}, {name: 'right', color: 'var(--right)', v: (p) => p.breast_right_min}],
        info: (p) => `${num(p.breast_min)} min (left ${num(p.breast_left_min)}, right ${num(p.breast_right_min)})`,
      }),
      bars({
        key: 'diapers', title: 'Diapers per day', projection: pr.diapers,
        series: [{name: 'wet', color: 'var(--wet)', v: (p) => p.wet_only}, {name: 'wet + dirty', color: 'url(#wet-dirty)', v: (p) => p.wet_and_dirty}, {name: 'dirty', color: 'var(--dirty)', v: (p) => p.dirty_only}],
        info: (p) => `${num(p.diapers)} diapers: ${num(p.wet_only)} wet, ${num(p.wet_and_dirty)} wet + dirty, ${num(p.dirty_only)} dirty`,
      }),
      bars({
        key: 'feeds', title: 'Feeds per day', projection: pr.feeds,
        series: [{name: 'feeds', color: 'var(--mut)', v: (p) => p.feeds}],
        info: (p) => `${num(p.feeds)} feeds` + (p.vomit ? `, ${num(p.vomit)} spit-up${p.vomit === 1 ? '' : 's'}` : ''),
      }),
      data.periods.some((p) => p.longest_night_gap_min != null) ? bars({
        key: 'night', title: 'Longest night stretch', unit: 'h',
        series: [{name: 'between feeds', color: 'var(--milk)', v: (p) => (p.longest_night_gap_min || 0) / 60}],
        note: 'The longest time between feeds overlapping 00:00–05:00, from the end of one feed to the start of the next. The bar of a day is the night before it.',
        info: (p) => p.longest_night_gap_min != null ? `longest stretch ${hours(p.longest_night_gap_min)}` : 'no night stretch',
      }) : null,
    ].filter(Boolean);
  }

  // Zoom: days in view, for all charts, remembered on the device.
  let zoom = Number(localStorage.getItem('chartZoom'));
  if (!ZOOMS.includes(zoom)) zoom = 14;
  // The chart the others follow when scrolled (the one last touched).
  let leader = null;
  const ref = () => charts.find((c) => c.spec.domain === span) || charts[0];
  // Where a chart looks: null at the right end (today), else a moment at a
  // fraction of the width.
  function anchorOf(c) {
    const s = c.scroll;
    if (!c.ctx || s.scrollLeft + s.clientWidth >= s.scrollWidth - 2) return null;
    return {t: c.ctx.at(s.scrollLeft + s.clientWidth / 2), frac: 0.5};
  }
  function paint(c, anchor) {
    const s = c.scroll, vw = s.clientWidth;
    if (!vw) return;
    const [t0, t1] = c.spec.domain();
    const days = Math.max((t1 - t0) / 86400, 1);
    const z = Math.min(zoom, days), ppd = vw / z, W = Math.max(vw, days * ppd);
    c.z = z; // the days actually in view
    const x = (t) => (t - t0) / 86400 * ppd, at = (px) => t0 + px / ppd * 86400;
    const left = anchor ? Math.min(Math.max(x(anchor.t) - anchor.frac * vw, 0), W - vw) : W - vw;
    const v0 = at(left), v1 = at(left + vw);
    const bucket = c.spec.bucket ? c.spec.bucket(z) : 'day';
    if (bucket !== 'day' && !cache[bucket]) fetchBucket(bucket);
    const fit = c.spec.fit(v0, v1, z);
    const H = c.spec.H, bottom = H - BOTTOM;
    const ctx = {x, at, z, W, fit, H};
    let g = STRIPES;
    for (const [py, , strong] of fit.grid) g += `<line x1="0" x2="${f(W)}" y1="${f(py)}" y2="${f(py)}" stroke="currentColor" stroke-opacity="${strong ? '.3' : '.08'}"/>`;
    let after = -Infinity; // where the label before ends
    for (const [t, label] of c.spec.ticks(t0, t1, z)) {
      const px = x(t), w = textW(label);
      if (px < 0 || px > W) continue;
      const a = Math.min(Math.max(px - w / 2, 0), W - w);
      if (a < after + 4) continue; // moved in from the edge, onto its neighbour
      after = a + w;
      g += `<text class="tick" data-l="${f(a)}" data-r="${f(a + w)}" x="${f(a + w / 2)}" y="${H - 4}" text-anchor="middle">${label}</text>`;
    }
    const d = c.spec.draw(ctx);
    let hits = '';
    if (c.spec.dayHits) {
      for (let day = dateOf(t0 + 3600); start(day) < t1; day = toDay(day, 1)) {
        hits += `<rect class="hit" data-a="${day}" data-b="${day}" x="${f(x(start(day)))}" y="0" width="${f(x(next(day)) - x(start(day)))}" height="${bottom}" fill="transparent"/>`;
      }
    }
    s.innerHTML = `<svg width="${f(W)}" height="${H}" role="img" aria-label="${esc(c.spec.title)}">${g}<g class="sel"></g>${d.under}${hits}${d.over}</svg>`;
    c.axis.setAttribute('height', H);
    c.axis.innerHTML = fit.grid.map(([py, label]) => `<text x="${AXIS - 4}" y="${f(py + 4)}" text-anchor="end">${label}</text>`).join('');
    c.over.setAttribute('height', H);
    c.over.innerHTML = c.spec.overlay ? c.spec.overlay(ctx) : '';
    s.scrollLeft = left;
    trim(c);
    c.ctx = ctx;
    c.fitKey = fit.key;
    const all = (span()[1] - span()[0]) / 86400;
    c.card.querySelector('[data-z="-1"]').disabled = zoom >= all;
    c.card.querySelector('[data-z="1"]').disabled = zoom <= ZOOMS[0];
    mark(c);
  }
  // Hides the date labels that the edge of the view would cut off.
  function trim(c) {
    const a = c.scroll.scrollLeft, b = a + c.scroll.clientWidth;
    for (const el of c.scroll.querySelectorAll('.tick')) {
      el.classList.toggle('cut', Number(el.dataset.l) < a - 1 || Number(el.dataset.r) > b + 1);
    }
  }
  // After scrolling: fit the scale to what is in view now.
  function settled(c) {
    const s = c.scroll, ctx = c.ctx;
    if (!ctx) return;
    const fit = c.spec.fit(ctx.at(s.scrollLeft), ctx.at(s.scrollLeft + s.clientWidth), c.z);
    if (fit.key !== c.fitKey) paint(c, {t: ctx.at(s.scrollLeft), frac: 0});
  }

  function build() {
    const keep = charts.length ? anchorOf(ref()) : null;
    const list = specs();
    // Explanations opened stay open when the page updates.
    const open = new Set([...root.querySelectorAll('.chart details[open]')].map((d) => d.closest('.chart').dataset.key));
    let html = data.viewer ? '<p class="mut">Up to and including yesterday.</p>' : '';
    for (const sp of list) {
      html += `<div class="card chart" data-key="${sp.key}"><div class="chart-head"><h2>${esc(sp.title)}</h2>${sp.choice ? `<span class="seg" role="group" aria-label="${sp.choice.label}">${sp.choice.options.map(([k, l]) => `<button type="button" data-ref="${k}" aria-pressed="${k === sp.choice.value}">${l}</button>`).join('')}</span>` : ''}<span class="zoom"><button type="button" data-z="-1" aria-label="Zoom out">−</button><button type="button" data-z="1" aria-label="Zoom in">+</button></span></div>` +
        `<div class="plot"><svg class="yaxis" width="${AXIS}"></svg><div class="scroll"></div><svg class="over"></svg></div><p class="pick"></p><p class="mut">${sp.legend}</p>${sp.about ? `<details${open.has(sp.key) ? ' open' : ''}><summary>About this chart</summary><p class="mut">${sp.about}</p></details>` : ''}</div>`;
    }
    root.innerHTML = html;
    charts = list.map((sp) => {
      const card = root.querySelector(`.chart[data-key="${sp.key}"]`);
      const c = {spec: sp, card, scroll: card.querySelector('.scroll'), axis: card.querySelector('.yaxis'), over: card.querySelector('.over')};
      for (const ev of ['pointerdown', 'touchstart', 'wheel']) c.scroll.addEventListener(ev, () => { leader = c; }, {passive: true});
      c.scroll.addEventListener('scroll', () => follow(c), {passive: true});
      return c;
    });
    for (const c of charts) paint(c, keep);
    showPick();
  }
  function repaintAll() {
    const anchor = charts.length ? anchorOf(ref()) : null;
    for (const c of charts) paint(c, anchor);
  }
  // Scrolling one chart scrolls the others to the same moment; once it
  // stops, each fits its scale to what is in view.
  let settleTimer = null;
  function follow(c) {
    trim(c);
    if (c === leader && c.ctx) {
      const t = c.ctx.at(c.scroll.scrollLeft);
      for (const o of charts) if (o !== c && o.ctx) o.scroll.scrollLeft = o.ctx.x(t);
    }
    clearTimeout(settleTimer);
    settleTimer = setTimeout(() => { for (const o of charts) settled(o); }, 150);
  }

  root.addEventListener('click', (e) => {
    const zb = e.target.closest('[data-z]');
    if (zb) {
      const days = (span()[1] - span()[0]) / 86400;
      const cur = Math.min(zoom, days);
      const z = Number(zb.dataset.z) > 0 ? [...ZOOMS].reverse().find((v) => v < cur) : ZOOMS.find((v) => v > cur);
      if (!z) return;
      const anchor = anchorOf(ref());
      zoom = z;
      localStorage.setItem('chartZoom', String(z));
      for (const c of charts) paint(c, anchor);
      showPick();
      return;
    }
    const rb = e.target.closest('[data-ref]');
    if (rb) {
      localStorage.setItem('growthRef', rb.dataset.ref);
      build();
      root.querySelector(`[data-ref="${rb.dataset.ref}"]`)?.focus({preventScroll: true});
      return;
    }
    const el = e.target.closest('[data-a]');
    const p = el ? pickOf(el) : null;
    pinned = !p || same(p, pinned) ? null : p;
    hover = null;
    showPick();
  });
  root.addEventListener('pointerover', (e) => {
    if (e.pointerType !== 'mouse' || pinned) return;
    const el = e.target.closest('[data-a]');
    const p = el ? pickOf(el) : null;
    if (!same(p, hover)) { hover = p; showPick(); }
  });
  root.addEventListener('pointerleave', () => { if (hover) { hover = null; showPick(); } });
  const pickOf = (el) => ({a: el.dataset.a, b: el.dataset.b, at: el.dataset.at ? Number(el.dataset.at) : null});
  const same = (x, y) => x && y && x.a === y.a && x.b === y.b && x.at === y.at;
  // The pick, in one chart: a band over its days, the weighing ringed.
  function mark(c) {
    const sel = pinned || hover, g = c.card.querySelector('g.sel');
    if (!g) return;
    g.innerHTML = '';
    for (const el of c.card.querySelectorAll('circle.on')) el.classList.remove('on');
    if (!sel || !c.ctx) return;
    const a = c.ctx.x(start(sel.a)), b = c.ctx.x(next(sel.b));
    g.innerHTML = `<rect x="${f(a)}" y="0" width="${f(Math.max(b - a, 2))}" height="${c.spec.H - BOTTOM}" class="pick-col"/>`;
    if (sel.at) for (const el of c.card.querySelectorAll(`circle[data-at="${sel.at}"]`)) el.classList.add('on');
  }
  function showPick() {
    const sel = pinned || hover;
    for (const c of charts) {
      mark(c);
      c.card.querySelector('.pick').textContent = sel ? c.spec.info(sel, c.z) || '' : '';
    }
  }

  const asViewer = () => root.dataset.as === 'viewer' ? '&as=viewer' : '';
  async function fetchBucket(bucket) {
    if (cache[bucket]) return;
    cache[bucket] = 'loading';
    try {
      const r = await fetch(`/api/charts?from=birth&bucket=${bucket}${asViewer()}`, {cache: 'no-store'});
      cache[bucket] = r.ok ? await r.json() : null;
    } catch (e) { cache[bucket] = null; }
    if (cache[bucket]) repaintAll();
  }
  async function load() { // whether it worked
    try {
      const r = await fetch(`/api/charts?from=birth&bucket=day${asViewer()}`, {cache: 'no-store', signal: AbortSignal.timeout(15000)});
      if (r.status === 401) { location.reload(); return false; }
      const j = await r.json();
      if (!r.ok) throw new Error(j.error || 'HTTP ' + r.status);
      data = j;
      cache.day = j;
      // Weeks and months again too, when next looked at.
      for (const b of ['week', 'month']) if (got(b)) delete cache[b];
      build();
      return true;
    } catch (e) {
      if (!data) root.innerHTML = `<div class="card"><p class="warn">Could not load the charts: ${esc(e.message)}</p></div>`;
      return false;
    }
  }
  let resizeTimer = null;
  addEventListener('resize', () => { clearTimeout(resizeTimer); resizeTimer = setTimeout(repaintAll, 200); });
  liveRefresh = load;
  load();
})();

// Live pages (data-live): refresh when the log changes (server-sent events)
// and when what is shown is more than data-live seconds old, for the times
// that move with the clock. A burst of changes gives one refresh, a second
// after the last; never while typing, nor while touching or scrolling,
// unless just back from being away. A phone may freeze the page without a
// word and wake it with a dead connection or no network yet, so this goes
// by the clock instead of by events, and tries until it worked.
(() => {
  const b = document.body;
  if (!b.dataset.live || !('EventSource' in window)) return;
  const every = Number(b.dataset.live) * 1000;
  let version = b.dataset.version; // the log's, as last heard
  let shownAt = Date.now(); // when what is shown was loaded
  let awakeAt = Date.now(); // when this last ran with the page in view
  let changedAt = 0, busyUntil = 0, retryAt = 0, back = false, running = false, es = null;
  for (const ev of ['pointerdown', 'touchstart', 'wheel', 'keydown', 'scroll']) {
    addEventListener(ev, () => { busyUntil = Date.now() + 2000; }, {passive: true, capture: true});
  }
  const typing = () => { const a = document.activeElement; return !!a && /^(INPUT|TEXTAREA|SELECT)$/.test(a.tagName); };
  const changed = (e) => { version = e.data; changedAt = Date.now(); };
  function connect() {
    if (es) es.close();
    es = new EventSource('/events');
    // On (re)connecting the server says the current version, so changes
    // missed meanwhile still count.
    es.addEventListener('hello', (e) => { if (e.data !== version) changed(e); });
    es.addEventListener('changed', changed);
  }
  async function refresh() {
    running = true;
    const from = Date.now();
    try {
      if (liveRefresh) {
        if (!await liveRefresh()) throw new Error('not loaded');
        shownAt = from;
        if (changedAt <= from) changedAt = 0;
        back = false;
        if (es.readyState === EventSource.CLOSED) connect();
      } else {
        // Is the server there? A reload without network gives an error page.
        const r = await fetch('/icon-32.png', {method: 'HEAD', cache: 'no-store', signal: AbortSignal.timeout(5000)});
        if (!r.ok) throw new Error('HTTP ' + r.status);
        location.reload();
        await new Promise((done) => setTimeout(done, 10000)); // still here: again
      }
    } catch (e) { retryAt = Date.now() + 2000; }
    running = false;
  }
  function check() {
    if (document.hidden) return;
    const now = Date.now(), old = every > 0 && now - shownAt > every;
    if (now - awakeAt > 30000) { // was away: the connection may be dead
      connect();
      back = old;
    }
    awakeAt = now;
    if (running || now < retryAt || typing() || (now < busyUntil && !back)) return;
    if (old || (changedAt && now - changedAt > 1000)) refresh();
  }
  connect();
  setInterval(check, 1000);
  document.addEventListener('visibilitychange', check);
  for (const ev of ['pageshow', 'focus', 'online']) addEventListener(ev, check);
})();
