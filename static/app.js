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

// Charts (/charts): drawn from /api/charts. Tapping a bar, day or weighing
// (or hovering with a mouse) picks it in every chart: marked, with each
// chart's numbers for it underneath. Tapping it again lets go.
let liveRefresh = null; // set by a page that refetches instead of reloading
if ($('charts')) (() => {
  const root = $('charts');
  const W = 640;
  const STRIPES = '<defs><pattern id="wet-dirty" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="6" height="6" fill="#4a7fb5"/><rect width="3" height="6" fill="#a5531d"/></pattern></defs>';
  const TEMP = [36.5, 37.5]; // the usual range for a newborn, °C
  const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  const MONTH = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
  const DOW = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
  const f = (v) => v.toFixed(1);
  const num = (v) => Number.isInteger(v) ? String(v) : v.toFixed(1);
  const pad2 = (n) => String(n).padStart(2, '0');
  const local = (d) => { const [y, m, dd] = d.split('-').map(Number); return new Date(y, m - 1, dd); };
  const iso = (t) => `${t.getFullYear()}-${pad2(t.getMonth() + 1)}-${pad2(t.getDate())}`;
  const dateOf = (ts) => iso(new Date(ts * 1000));
  const start = (d) => local(d).getTime() / 1000;
  const next = (d) => { const t = local(d); t.setDate(t.getDate() + 1); return t.getTime() / 1000; };
  const longDay = (d) => { const t = local(d); return `${DOW[t.getDay()]} ${t.getDate()} ${MON[t.getMonth()]}`; };
  const hm = (ts) => { const t = new Date(ts * 1000); return `${pad2(t.getHours())}:${pad2(t.getMinutes())}`; };
  const hours = (min) => `${Math.floor(min / 60)}h${pad2(Math.round(min % 60))}`;
  const signed = (v, d = 0) => (v > 0 ? '+' : v < 0 ? '−' : '') + Math.abs(v).toFixed(d);
  const inSel = (d, s) => s && d >= s.a && d <= s.b;
  // A round step for about n grid lines up to max (1, 2 or 5 × 10^k, at least 1).
  function gridStep(max, n) {
    const raw = Math.max(max / n, 1e-9), mag = 10 ** Math.floor(Math.log10(raw));
    return Math.max(1, [1, 2, 5, 10].map((m) => m * mag).find((s) => s >= raw));
  }
  const svgOpen = (h, label) => `<svg viewBox="0 0 ${W} ${h}" width="100%" role="img" aria-label="${esc(label)}">`;
  const swatch = (c) => `<svg class="swatch" width="11" height="11">${STRIPES}<rect width="11" height="11" fill="${c}"/></svg>`;
  function todayMarker(x, top, bottom) {
    const end = x > W - 48, dx = end ? -4 : 4;
    return `<line x1="${f(x)}" x2="${f(x)}" y1="${top}" y2="${bottom}" class="chart-today"/><text x="${f(x + dx)}" y="${top + 10}" text-anchor="${end ? 'end' : 'start'}" class="chart-today-l">today</text>`;
  }

  // The window: the last 2 weeks, month or 3 months, or since birth;
  // remembered on this device.
  const RANGES = [['14', '2 weeks'], ['31', '1 month'], ['91', '3 months'], ['birth', 'since birth']];
  let range = localStorage.getItem('chartsRange') || '14';
  if (!RANGES.some(([k]) => k === range)) range = '14';
  const bar = document.createElement('div');
  bar.className = 'range';
  bar.innerHTML = RANGES.map(([k, l]) => `<button type="button" data-range="${k}">${l}</button>`).join('');
  const top = document.createElement('div');
  top.className = 'chart-nav';
  top.append(bar);
  root.before(top);
  // Moved back in time, or into a week's days: the dates shown instead.
  let win = null;
  const nav = document.createElement('div');
  nav.className = 'win';
  nav.innerHTML = '<button type="button" data-shift="-1" aria-label="Earlier">‹</button><span></span><button type="button" data-shift="1" aria-label="Later">›</button><button type="button" class="drill" hidden>Show these days</button><button type="button" class="cmp" aria-pressed="false">compare</button>';
  top.append(nav);
  const pressed = () => { for (const b of bar.children) b.setAttribute('aria-pressed', String(!win && b.dataset.range === range)); };
  // Comparing: the period before, as grey bars behind.
  let compare = localStorage.getItem('chartsCompare') !== 'no';
  nav.querySelector('.cmp').setAttribute('aria-pressed', String(compare));
  pressed();
  const toDay = (d, n) => { const t = local(d); t.setDate(t.getDate() + n); return iso(t); };
  const daysBetween = (a, b) => Math.round((local(b) - local(a)) / 86400000) + 1;
  function setWin(w) { win = w; pinned = hover = null; pressed(); load(); }
  // Earlier (-1) or later (1) by the window's length; back to the preset
  // when that reaches today.
  function shift(dir) {
    if (!data) return;
    // Steps of the length asked for (a window is cut short at birth).
    const n = win ? daysBetween(win.from, win.to) : range === 'birth' ? daysBetween(data.from, data.to) : Number(range);
    const lastDay = dateOf(data.now);
    let to = dir < 0 ? toDay(data.from, -1) : toDay(win ? win.to : data.to, n);
    if (dir > 0 && to >= lastDay) {
      to = lastDay;
      if (range !== 'birth' && n === Number(range)) { setWin(null); return; }
    }
    if (dir < 0 && data.birth && to < dateOf(data.birth)) return;
    setWin({from: toDay(to, 1 - n), to});
  }
  bar.addEventListener('click', (e) => {
    const b = e.target.closest('[data-range]');
    if (!b || (b.dataset.range === range && !win)) return;
    range = b.dataset.range;
    localStorage.setItem('chartsRange', range);
    setWin(null);
  });
  nav.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.classList.contains('cmp')) {
      compare = !compare;
      localStorage.setItem('chartsCompare', compare ? 'yes' : 'no');
      b.setAttribute('aria-pressed', String(compare));
      load();
    } else if (b.dataset.shift) shift(Number(b.dataset.shift));
    else if (b.dataset.from) setWin({from: b.dataset.from, to: b.dataset.to});
  });
  // Swiping sideways over the charts moves the window (vertical scrolling
  // stays the page's).
  let swipe = null, swiped = false;
  root.addEventListener('pointerdown', (e) => { if (e.pointerType !== 'mouse') swipe = {x: e.clientX, y: e.clientY}; });
  root.addEventListener('pointerup', (e) => {
    if (!swipe) return;
    const dx = e.clientX - swipe.x, dy = e.clientY - swipe.y;
    swipe = null;
    if (Math.abs(dx) > 60 && Math.abs(dx) > 2 * Math.abs(dy)) { swiped = true; shift(dx < 0 ? 1 : -1); }
  });
  root.addEventListener('pointercancel', () => { swipe = null; });
  function navState() {
    const span = nav.querySelector('span');
    span.textContent = data.from === data.to ? longDay(data.from) : `${longDay(data.from)} – ${longDay(data.to)}`;
    nav.querySelector('[data-shift="-1"]').disabled = !!data.birth && start(data.from) <= data.birth;
    nav.querySelector('[data-shift="1"]').disabled = data.to >= dateOf(data.now);
    const d = nav.querySelector('.drill');
    const sel = pinned;
    d.hidden = !(sel && data.bucket !== 'day' && sel.a !== sel.b);
    if (!d.hidden) { d.dataset.from = sel.a; d.dataset.to = sel.b < data.to ? sel.b : data.to; }
  }
  function query() {
    const q = new URLSearchParams();
    if (win) { q.set('from', win.from); q.set('to', win.to); }
    else if (range === 'birth') q.set('from', 'birth');
    else { const t = new Date(); t.setDate(t.getDate() - Number(range) + 1); q.set('from', iso(t)); }
    if (root.dataset.as === 'viewer') q.set('as', 'viewer');
    return '?' + q;
  }

  let data = null, prev = null;
  let pinned = null, hover = null; // {a, b}: the first and last date picked; at: a weighing
  let charts = [];

  // The period's name, and how its numbers are meant.
  function periodName(p) {
    if (data.bucket === 'day') return longDay(p.date);
    if (data.bucket === 'week') return `Week of ${longDay(p.date)}`;
    const t = local(p.date);
    return `${MONTH[t.getMonth()]} ${t.getFullYear()}`;
  }
  function prevName() {
    const n = daysBetween(prev.from, prev.to);
    return n % 7 === 0 && n <= 91 ? `the ${n === 7 ? 'week' : n / 7 + ' weeks'} before` : `the ${n} days before`;
  }
  function periodNote(p) {
    if (data.bucket === 'day') return p.partial ? ' so far' : '';
    return ` a day, over ${p.days} day${p.days === 1 ? '' : 's'}${p.partial ? ' (not complete)' : ''}`;
  }
  function tick(p) {
    if (data.bucket === 'day') return p.date.slice(5);
    const t = local(p.date);
    return data.bucket === 'week' ? `${t.getDate()}/${t.getMonth() + 1}` : MON[t.getMonth()];
  }

  // Stacked bars per period, with a band behind them (the target) and the
  // expected total by midnight for today.
  function bars({title, series, unit = '', band = false, projection = null, note = '', info, show = (v) => `${num(Math.round(v * 10) / 10)}${unit ? ' ' + unit : ''}`}) {
    const ps = data.periods, n = ps.length, h = 180, pad = 40;
    const total = (p) => series.reduce((a, s) => a + (s.v(p) || 0), 0);
    // The period before, aligned from the end.
    const ghost = (i) => prev && prev.periods[prev.periods.length - (n - i)];
    const dataMax = Math.max(1, ...ps.map(total), projection || 0, ...ps.map((p) => band && p.target_ml ? p.target_ml[1] : 0),
      ...ps.map((p, i) => ghost(i) ? total(ghost(i)) : 0));
    const step = gridStep(dataMax, 5), max = Math.ceil(dataMax / step) * step;
    const bw = (W - pad) / Math.max(1, n);
    const y = (v) => h - v / max * (h - 10);
    let s = svgOpen(h + 20, title) + STRIPES;
    for (let v = 0; v <= max + 1e-9; v += step) {
      const label = v + step > max + 1e-9 && unit ? `${num(v)} ${unit}` : num(v);
      s += `<line x1="${pad}" x2="${W}" y1="${f(y(v))}" y2="${f(y(v))}" stroke="currentColor" stroke-opacity="${v === 0 ? '.3' : '.1'}"/><text x="${pad - 4}" y="${f(y(v) + 4)}" text-anchor="end">${label}</text>`;
    }
    s += '<g class="sel"></g>';
    if (band) {
      // One shape through the periods' middles, broken where one has none.
      const runs = [[]];
      ps.forEach((p, i) => {
        if (p.target_ml) runs[runs.length - 1].push([pad + (i + 0.5) * bw, p.target_ml[0], p.target_ml[1]]);
        else if (runs[runs.length - 1].length) runs.push([]);
      });
      for (const run of runs.filter((r) => r.length)) {
        const a = run[0], b = run[run.length - 1];
        const pts = [[a[0] - bw * 0.45, a[2]], ...run.map((q) => [q[0], q[2]]), [b[0] + bw * 0.45, b[2]],
          [b[0] + bw * 0.45, b[1]], ...run.slice().reverse().map((q) => [q[0], q[1]]), [a[0] - bw * 0.45, a[1]]];
        s += `<polygon points="${pts.map(([x, v]) => `${f(x)},${f(y(v))}`).join(' ')}" class="band"/>`;
      }
    }
    const every = Math.max(1, Math.ceil(n / 8));
    ps.forEach((p, i) => {
      const g = ghost(i);
      if (g && total(g) > 0) {
        const gy = y(total(g));
        s += `<rect x="${f(pad + i * bw + bw * 0.05)}" y="${f(gy)}" width="${f(bw * 0.9)}" height="${f(h - gy)}" class="ghost-bar"/><line x1="${f(pad + i * bw + bw * 0.05)}" x2="${f(pad + i * bw + bw * 0.95)}" y1="${f(gy)}" y2="${f(gy)}" class="ghost-top"/>`;
      }
    });
    ps.forEach((p, i) => {
      const x = pad + i * bw + bw * 0.15;
      let top = h;
      for (const se of series) {
        const bh = (se.v(p) || 0) / max * (h - 10);
        top -= bh;
        if (bh > 0) s += `<rect x="${f(x)}" y="${f(top)}" width="${f(bw * 0.7)}" height="${f(bh)}" fill="${se.color}"/>`;
      }
      if (projection && i === n - 1 && p.partial && projection > total(p)) {
        const py = y(projection);
        s += `<rect x="${f(x)}" y="${f(py)}" width="${f(bw * 0.7)}" height="${f(top - py)}" fill="none" stroke="currentColor" stroke-opacity=".55" stroke-dasharray="3 3"/><text x="${f(x + bw * 0.35)}" y="${f(Math.max(py - 3, 9))}" text-anchor="middle">~${Math.round(projection)}</text>`;
      }
      if (i % every === 0) s += `<text x="${f(x + bw * 0.35)}" y="${h + 14}" text-anchor="middle">${tick(p)}</text>`;
    });
    ps.forEach((p, i) => {
      s += `<rect class="hit" data-a="${p.date}" data-b="${p.until || p.date}" x="${f(pad + i * bw)}" y="0" width="${f(bw)}" height="${h}" fill="transparent"/>`;
    });
    s += '</svg>';
    const legend = series.map((se) => `${swatch(se.color)} ${esc(se.name)} `).join('') +
      (prev ? ` · grey: ${prevName()}` : '') +
      (projection ? " · dashed box: expected by midnight at the last 24 hours' rate" : '') + note;
    const find = (sel) => ps.findIndex((p) => sel.a >= p.date && sel.a <= (p.until || p.date));
    return {
      title, svg: s, legend,
      mark(sel, g) {
        const i = find(sel);
        if (i >= 0) g.innerHTML = `<rect x="${f(pad + i * bw)}" y="0" width="${f(bw)}" height="${h}" class="pick-col"/>`;
      },
      info(sel) {
        const i = find(sel);
        if (i < 0) return '';
        const p = ps[i];
        const g = ghost(i);
        const before = g ? ` · vs ${data.bucket === 'day' ? longDay(g.date) : periodName(g).replace(/^Week/, 'week')}: ${show(total(g))}` : '';
        return `${periodName(p)}: ${info(p, i === n - 1 ? projection : null)}${periodNote(p)}${before}`;
      },
    };
  }

  // A chart over time (temperatures): x from the window's first day to its end.
  function timeAxis(h, b, l) {
    const from = start(data.from), to = Math.min(data.now + 1, next(data.to));
    const x = (t) => l + (t - from) / Math.max(1, to - from) * (W - l - 8);
    const days = [];
    for (let d = data.from; start(d) < to; d = dateOf(next(d) + 3600)) days.push(d);
    const every = Math.max(1, Math.ceil(days.length / 8));
    let s = '', hits = '';
    days.forEach((d, i) => {
      const x0 = x(start(d)), x1 = x(Math.min(next(d), to));
      if (i % every === 0) {
        const t = local(d);
        s += `<line x1="${f(x0)}" x2="${f(x0)}" y1="8" y2="${h - b}" stroke="currentColor" stroke-opacity=".06"/><text x="${f(x0)}" y="${h - 4}" text-anchor="middle">${t.getDate()}/${t.getMonth() + 1}</text>`;
      }
      hits += `<rect class="hit" data-a="${d}" data-b="${d}" x="${f(x0)}" y="0" width="${f(Math.max(0, x1 - x0))}" height="${h - b}" fill="transparent"/>`;
    });
    const mark = (sel, g) => {
      const a = Math.max(start(sel.a), from), z = Math.min(next(sel.b), to);
      if (z > a) g.innerHTML = `<rect x="${f(x(a))}" y="0" width="${f(x(z) - x(a))}" height="${h - b}" class="pick-col"/>`;
    };
    return {x, grid: s, hits, mark};
  }

  function tempChart() {
    const ts = data.temps;
    if (!ts.length) return null;
    let [lo, hi] = ts.reduce(([a, b], [, v]) => [Math.min(a, v - 0.2), Math.max(b, v + 0.2)], [TEMP[0] - 0.5, TEMP[1] + 0.5]);
    lo = Math.floor(lo * 2) / 2; hi = Math.ceil(hi * 2) / 2;
    const h = 200, b = 20, l = 44;
    const ax = timeAxis(h, b, l), y = (v) => 8 + (hi - v) / (hi - lo) * (h - b - 8);
    let s = svgOpen(h, 'Temperature') + `<rect x="${l}" y="${f(y(TEMP[1]))}" width="${W - l - 8}" height="${f(y(TEMP[0]) - y(TEMP[1]))}" fill="#2f6f5e" fill-opacity=".12"/>`;
    for (let v = lo; v <= hi + 1e-9; v += 0.5) {
      s += `<line x1="${l}" x2="${W - 8}" y1="${f(y(v))}" y2="${f(y(v))}" stroke="currentColor" stroke-opacity=".08"/><text x="2" y="${f(y(v) + 4)}">${v.toFixed(1)}°</text>`;
    }
    s += ax.grid + '<g class="sel"></g>';
    s += `<polyline points="${ts.map(([t, v]) => `${f(ax.x(t))},${f(y(v))}`).join(' ')}" fill="none" stroke="#6b6b70" stroke-opacity=".5" stroke-width="1.5"/>`;
    s += ax.hits;
    for (const [t, v] of ts) {
      const out = v < TEMP[0] || v > TEMP[1];
      s += `<circle cx="${f(ax.x(t))}" cy="${f(y(v))}" r="3.5" fill="${out ? '#c0503e' : '#2f6f5e'}"><title>${dateOf(t)} ${hm(t)} ${v.toFixed(1)} °C</title></circle>`;
    }
    s += '</svg>';
    return {
      title: '🌡️ Temperature', svg: s, mark: ax.mark,
      legend: `Band: the usual range for a newborn, ${TEMP[0].toFixed(1)}–${TEMP[1].toFixed(1)} °C; readings outside it in red. A reference, not a diagnosis.`,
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
  function weighingText(ws, i, withDay = true) {
    const w = ws[i], prev = ws[i - 1];
    let s = `${withDay ? longDay(dateOf(w.at)) + ' ' : ''}${hm(w.at)}: ${w.g} g`;
    if (w.birth) return s + ' (birth weight)';
    if (w.who) s += ` · ${w.who}`;
    if (prev) {
      const days = (w.at - prev.at) / 86400, dg = w.g - prev.g;
      s += ` · ${signed(dg)} g since ${prev.birth ? 'birth' : longDay(dateOf(prev.at))}`;
      if (days >= 0.9) s += ` (${signed(dg / days)} g a day)`;
    }
    return s;
  }
  function weighingsInfo(ws, sel, extra) {
    const idx = ws.map((w, i) => i).filter((i) => sel.at ? ws[i].at === sel.at : inSel(dateOf(ws[i].at), sel));
    return idx.slice(-3).map((i) => weighingText(ws, i) + (extra ? extra(ws[i]) : '')).join('; ');
  }
  // A weighing's dot: picked on its own (its day elsewhere).
  const dot = (cx, cy, w, title) => `<circle class="hit${w.birth ? '' : ' w'}" data-a="${dateOf(w.at)}" data-b="${dateOf(w.at)}" data-at="${w.at}" cx="${f(cx)}" cy="${f(cy)}" r="3.5" fill="#c0503e"><title>${esc(title)}</title></circle>`;
  // The picked day on an axis of days since birth.
  const ageMark = (x, top, bottom) => (sel, g) => {
    const a = (start(sel.a) - data.birth) / 86400, z = (next(sel.b) - data.birth) / 86400;
    const x0 = Math.max(x(Math.max(a, 0)), x(0), 40), x1 = Math.min(x(z), W - 8);
    if (x1 > x0) g.innerHTML = `<rect x="${f(x0)}" y="${top}" width="${f(Math.max(x1 - x0, 2))}" height="${bottom - top}" class="pick-col"/>`;
  };

  // The window as ages since birth: [first, last] in days; `end` is
  // whether it reaches now (then a little room after today).
  function ageWindow(cap = Infinity) {
    const a0 = Math.max(0, (start(data.from) - data.birth) / 86400);
    const now = (data.now - data.birth) / 86400;
    const end = next(data.to) > data.now;
    let a1 = end ? now + 2 : (next(data.to) - data.birth) / 86400;
    a1 = Math.min(Math.max(a1, a0 + 3), cap);
    return [a0, a1];
  }
  // Ticks for ages: every few days, weeks or months, depending on the span.
  function ageTicks(a0, a1) {
    const span = a1 - a0, out = [];
    if (span <= 24) {
      const step = span <= 10 ? 1 : span <= 16 ? 2 : 3;
      for (let d = Math.ceil(a0 / step) * step; d <= a1; d += step) out.push([d, d ? `day ${d}` : 'birth']);
    } else if (span <= 70) {
      for (let k = Math.ceil(a0 / 7); k * 7 <= a1; k++) out.push([k * 7, k ? `${k}w` : 'birth']);
    } else {
      const month = 365.25 / 12, every = span > 15 * month ? 2 : 1;
      for (let m = Math.ceil(a0 / month / every) * every; m * month <= a1; m += every) out.push([m * month, m ? `${m}m` : 'birth']);
    }
    return out;
  }
  // The weighings to draw on [a0, a1]: those in it, and one either side
  // so the line runs to the edges (clipped there).
  function within(pts, a0, a1) {
    const i = pts.findIndex((p) => p[0] >= a0), j = pts.findLastIndex((p) => p[0] <= a1);
    const lo = i < 0 ? pts.length - 1 : Math.max(0, i - 1), hi = j < 0 ? 0 : Math.min(pts.length - 1, j + 1);
    return {lo, hi, inside: pts.filter((p) => p[0] >= a0 && p[0] <= a1)};
  }
  const clip = (id, l, top, r, bottom) => `<defs><clipPath id="${id}"><rect x="${l - 5}" y="${top - 5}" width="${r - l + 10}" height="${bottom - top + 10}"/></clipPath></defs>`;

  function growthChart() {
    if (!data.birth) return null;
    const ws = weighings();
    if (!ws.length) return null;
    const pts = ws.map((w) => [(w.at - data.birth) / 86400, w.g]);
    const [a0, a1] = ageWindow();
    const who = data.who;
    const curve = (k) => who ? who.ages.map((d, j) => [d, who.grams[k][j]]).filter((p) => p[1] != null && p[0] >= Math.floor(a0) && p[0] <= Math.ceil(a1)) : [];
    const [p3, p15, p50, p85, p97] = [0, 1, 2, 3, 4].map(curve);
    const near = within(pts, a0, a1);
    const ys = [...near.inside.map((p) => p[1]), ...p3.map((p) => p[1]), ...p97.map((p) => p[1])];
    if (!ys.length) ys.push(...pts.slice(near.lo, near.hi + 1).map((p) => p[1]));
    const range = Math.max(...ys) - Math.min(...ys);
    const unit = range > 3000 ? 500 : range > 1200 ? 250 : 100;
    const lo = Math.floor((Math.min(...ys) - unit / 2) / unit) * unit, hi = Math.ceil((Math.max(...ys) + unit / 2) / unit) * unit;
    const h = 220, b = 20, l = 44;
    const x = (d) => l + (d - a0) / (a1 - a0) * (W - l - 8), y = (g) => 8 + (hi - g) / (hi - lo) * (h - b - 8);
    const line = (c) => c.map(([d, g]) => `${f(x(d))},${f(y(g))}`).join(' ');
    const band = (a, z) => line([...a, ...z.slice().reverse()]);
    let s = svgOpen(h, 'Weight against the WHO growth standard') + clip('clip-growth', l, 8, W - 8, h - b);
    const step = gridStep(hi - lo, 5);
    for (let g = Math.ceil(lo / step) * step; g <= hi; g += step) {
      s += `<line x1="${l}" x2="${W - 8}" y1="${f(y(g))}" y2="${f(y(g))}" stroke="currentColor" stroke-opacity=".08"/><text x="2" y="${f(y(g) + 4)}">${(g / 1000).toFixed(step >= 1000 ? 0 : step >= 100 ? 1 : 2)} kg</text>`;
    }
    for (const [d, label] of ageTicks(a0, a1)) s += `<text x="${f(x(d))}" y="${h - 4}" text-anchor="${x(d) < l + 20 ? 'start' : x(d) > W - 30 ? 'end' : 'middle'}">${label}</text>`;
    s += '<g class="sel"></g><g clip-path="url(#clip-growth)">';
    if (p50.length) {
      s += `<polygon points="${band(p3, p97)}" fill="#2f6f5e" fill-opacity=".10"/><polygon points="${band(p15, p85)}" fill="#2f6f5e" fill-opacity=".14"/>`;
      s += `<polyline points="${line(p50)}" fill="none" stroke="#2f6f5e" stroke-opacity=".6" stroke-dasharray="4 4"/>`;
    }
    const age = (data.now - data.birth) / 86400;
    if (age >= a0 && age <= a1 && age - pts[pts.length - 1][0] >= 1) s += todayMarker(x(age), 8, h - b);
    s += `<polyline points="${line(pts.slice(near.lo, near.hi + 1))}" fill="none" stroke="#c0503e" stroke-width="2"/>`;
    ws.forEach((w, i) => { if (pts[i][0] >= a0 - 1e-6 && pts[i][0] <= a1) s += dot(x(pts[i][0]), y(w.g), w, weighingText(ws, i)); });
    s += '</g></svg>';
    return {
      title: '⚖️ Growth', svg: s, mark: ageMark(x, 8, h - b),
      legend: p50.length ? 'Red: weighings. Bands: WHO weight-for-age P3–P97 and P15–P85; dashed: median. A reference, not a diagnosis.'
        : 'To compare with the WHO growth standard, set <code>sex</code> in the config and put the WHO weight-for-age table on the server (see data/README.md).',
      info: (sel) => weighingsInfo(ws, sel),
    };
  }

  function changeChart() {
    const c = data.change;
    if (!c || !data.birth) return null;
    const span = c.span;
    const [a0, a1] = ageWindow(span);
    if (a0 >= span) return null; // past the first month: only the WHO chart applies
    const ws = weighings();
    const pts = ws.map((w) => [(w.at - data.birth) / 86400, w.change || 0]);
    const n = c.percentiles.length;
    const shown = c.ages.map((d, j) => [d, j]).filter(([d]) => d >= a0 - 0.25 && d <= a1 + 0.25);
    const col = (k) => shown.map(([d, j]) => [d, c.percent[k][j]]);
    const near = within(pts, a0, a1);
    const ys = [...shown.flatMap(([, j]) => c.percent.map((r) => r[j])), ...near.inside.map((p) => p[1])];
    const lo = Math.floor(Math.min(...ys) - 1), hi = Math.ceil(Math.max(...ys) + 1);
    const h = 220, b = 20, l = 40;
    const x = (d) => l + (d - a0) / (a1 - a0) * (W - l - 8), y = (v) => 8 + (hi - v) / (hi - lo) * (h - b - 8);
    const line = (p) => p.map(([d, v]) => `${f(x(d))},${f(y(v))}`).join(' ');
    const band = (a, z) => line([...a, ...z.slice().reverse()]);
    let s = svgOpen(h, 'Weight change since birth') + clip('clip-change', l, 8, W - 8, h - b);
    const step = hi - lo > 20 ? 5 : 2;
    for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) {
      s += `<line x1="${l}" x2="${W - 8}" y1="${f(y(v))}" y2="${f(y(v))}" stroke="currentColor" stroke-opacity="${v === 0 ? '.35' : '.08'}"/><text x="2" y="${f(y(v) + 4)}">${v > 0 ? '+' : ''}${v}%</text>`;
    }
    for (const [d, label] of ageTicks(a0, a1)) s += `<text x="${f(x(d))}" y="${h - 4}" text-anchor="${x(d) < l + 20 ? 'start' : x(d) > W - 30 ? 'end' : 'middle'}">${label}</text>`;
    s += '<g class="sel"></g><g clip-path="url(#clip-change)">';
    if (n >= 7) {
      s += `<polygon points="${band(col(0), col(n - 1))}" fill="#4a7fb5" fill-opacity=".10"/><polygon points="${band(col(2), col(n - 3))}" fill="#4a7fb5" fill-opacity=".14"/>`;
    }
    const mid = c.percentiles.includes(50) ? c.percentiles.indexOf(50) : Math.floor(n / 2);
    s += `<polyline points="${line(col(mid))}" fill="none" stroke="#4a7fb5" stroke-opacity=".7" stroke-dasharray="4 4"/>`;
    const age = (data.now - data.birth) / 86400;
    if (age >= a0 && age <= a1 && (!pts.length || age - pts[pts.length - 1][0] >= 1)) s += todayMarker(x(age), 8, h - b);
    s += `<polyline points="${line(pts.slice(near.lo, near.hi + 1))}" fill="none" stroke="#c0503e" stroke-width="2"/>`;
    ws.forEach((w, i) => {
      if (!w.birth && pts[i][0] >= a0 && pts[i][0] <= a1) s += dot(x(pts[i][0]), y(pts[i][1]), w, `day ${f(pts[i][0])}: ${signed(w.change, 1)}%${w.change_p ? ' · ' + w.change_p : ''}`);
    });
    s += '</g></svg>';
    const lbl = (k) => `P${c.percentiles[k]}`;
    const bands = n >= 7 ? `Bands: ${lbl(0)}–${lbl(n - 1)} and ${lbl(2)}–${lbl(n - 3)}, dashed` : 'Dashed';
    return {
      title: '📉 Weight change since birth', svg: s, mark: ageMark(x, 8, h - b),
      legend: `Red: her weighings. ${bands}: median, for newborns after ${esc(c.delivery)} (Paul et al., Pediatrics 2016, all feeding types; read from the published figure, so approximate, especially in the first two days). A reference, not a diagnosis.`,
      info: (sel) => {
        const r = ws.filter((w) => !w.birth && (sel.at ? w.at === sel.at : inSel(dateOf(w.at), sel)) && (w.at - data.birth) / 86400 <= span);
        return r.slice(-3).map((w) => `${longDay(dateOf(w.at))}: ${signed(w.change, 1)}% since birth${w.change_p ? ' · ' + w.change_p : ''}`).join('; ');
      },
    };
  }

  function perKgChart() {
    const pk = data.per_kg;
    if (!pk || pk.days.every((d) => d.intake == null && d.growth == null)) return null;
    const days = pk.days, n = days.length, fit = pk.fit;
    const l = 40, r = 8, topH = 130, gap = 26, botH = 90, axis = 18, h = topH + gap + botH + axis;
    const bw = (W - l - r) / n, cx = (i) => l + (i + 0.5) * bw;
    const nice = (v, step) => Math.max(Math.ceil(v / step) * step, step);
    const imax = nice(Math.max(0, ...days.map((d) => d.intake || 0), fit.baseline || 0) * 1.05, 50);
    const yi = (v) => 8 + (imax - v) / imax * (topH - 8);
    const gs = days.map((d) => d.growth).filter((g) => g != null);
    const glo = -nice(-Math.min(0, ...gs), 10), ghi = nice(Math.max(0, ...gs), 10);
    const y0 = topH + gap, yg = (v) => y0 + (ghi - v) / (ghi - glo) * botH;
    let s = svgOpen(h, 'Intake and growth per kg');
    for (let v = 0; v <= imax; v += imax > 200 ? 100 : 50) {
      s += `<line x1="${l}" x2="${W - r}" y1="${f(yi(v))}" y2="${f(yi(v))}" stroke="currentColor" stroke-opacity=".08"/><text x="2" y="${f(yi(v) + 4)}">${v}</text>`;
    }
    s += `<text x="${l + 4}" y="20" opacity=".7">bottle ml per kg per day</text>`;
    for (let v = glo; v <= ghi + 1e-9; v += 10) {
      s += `<line x1="${l}" x2="${W - r}" y1="${f(yg(v))}" y2="${f(yg(v))}" stroke="currentColor" stroke-opacity="${v === 0 ? '.35' : '.08'}"/><text x="2" y="${f(yg(v) + 4)}">${v ? signed(v) : '0'}</text>`;
    }
    s += `<text x="${l}" y="${f(y0 - 6)}" opacity=".7">grams gained per kg per day</text>`;
    let first = days.findIndex((d) => d.day_of_life >= pk.fit_from_day);
    if (first < 0) first = n;
    if (first > 0) s += `<rect x="${l}" y="0" width="${f(first * bw)}" height="${topH}" fill="currentColor" fill-opacity=".04"/><text x="${f(l + first * bw / 2)}" y="${topH - 4}" text-anchor="middle" opacity=".55">first week</text>`;
    s += '<g class="sel"></g>';
    if (fit.baseline != null) s += `<line x1="${l}" x2="${W - r}" y1="${f(yi(fit.baseline))}" y2="${f(yi(fit.baseline))}" stroke="#2f6f5e" stroke-opacity=".7" stroke-dasharray="5 4"/>`;
    s += `<polyline points="${days.map((d, i) => d.intake == null ? null : `${f(cx(i))},${f(yi(d.intake))}`).filter(Boolean).join(' ')}" fill="none" stroke="#2f6f5e" stroke-width="2"/>`;
    const every = Math.max(1, Math.ceil(n / 8));
    days.forEach((d, i) => {
      if (d.intake != null) s += `<circle cx="${f(cx(i))}" cy="${f(yi(d.intake))}" r="3.5"${d.breast ? ' class="hollow"' : ' fill="#2f6f5e"'} stroke="#2f6f5e" stroke-width="1.5"/>`;
      if (d.growth != null) {
        const a = yg(Math.max(d.growth, 0)), z = yg(Math.min(d.growth, 0));
        s += `<rect x="${f(cx(i) - bw * 0.3)}" y="${f(a)}" width="${f(bw * 0.6)}" height="${f(Math.max(z - a, 0.5))}" fill="${d.growth >= 0 ? '#2f6f5e' : '#c0503e'}" fill-opacity=".8"/>`;
      }
      if (i % every === 0) s += `<text x="${f(cx(i))}" y="${h - 4}" text-anchor="middle">${d.date.slice(5)}</text>`;
    });
    days.forEach((d, i) => { s += `<rect class="hit" data-a="${d.date}" data-b="${d.date}" x="${f(l + i * bw)}" y="0" width="${f(bw)}" height="${h - axis}" fill="transparent"/>`; });
    s += '</svg>';
    const estimate = fit.baseline != null
      ? `Baseline (dashed): ~${fit.baseline} ml/kg a day at zero growth, plus ~${fit.cost} ml per gram gained (${fit.days} days).`
      : `No baseline yet: ${esc(fit.error)}.`;
    const idx = (sel) => days.map((d, i) => i).filter((i) => inSel(days[i].date, sel));
    return {
      title: '⚖️🍼 Per kg', svg: s,
      legend: `Per full day; weights interpolated between weighings. Hollow: also at the breast (not measured). ${estimate}`,
      mark(sel, g) {
        const is = idx(sel);
        if (is.length) g.innerHTML = `<rect x="${f(l + is[0] * bw)}" y="0" width="${f(is.length * bw)}" height="${h - axis}" class="pick-col"/>`;
      },
      info(sel) {
        const is = idx(sel);
        if (!is.length) return '';
        const one = (d) => [d.intake != null ? `${d.intake} ml/kg${d.breast ? ' (and at the breast)' : ''}` : null,
          d.growth != null ? `${signed(d.growth, 1)} g/kg gained` : null].filter(Boolean).join(' · ');
        if (is.length === 1) return `${longDay(days[is[0]].date)} (day ${days[is[0]].day_of_life}): ${one(days[is[0]]) || 'nothing logged'}`;
        const avg = (k) => { const v = is.map((i) => days[i][k]).filter((x) => x != null); return v.length ? v.reduce((a, b) => a + b, 0) / v.length : null; };
        const it = avg('intake'), gr = avg('growth');
        return [it != null ? `${Math.round(it)} ml/kg` : null, gr != null ? `${signed(gr, 1)} g/kg gained` : null].filter(Boolean).join(' · ') + ' a day on average';
      },
    };
  }

  function build() {
    const pr = data.projection || {};
    const list = [
      changeChart(), growthChart(), perKgChart(), tempChart(),
      bars({
        title: 'Bottle per day', unit: 'ml', band: true, projection: pr.total_ml,
        series: [{name: 'breast milk', color: '#2f6f5e', v: (p) => p.breastmilk_ml}, {name: 'formula', color: '#c08a3e', v: (p) => p.formula_ml}],
        note: ' · band: the daily target, 150–180 ml/kg; in the first days the build-up, 10–20 ml per feed on day 1, 20–30 on day 2 and so on, for the planned number of feeds',
        info: (p, proj) => `${num(p.total_ml)} ml (${num(p.breastmilk_ml)} breast milk, ${num(p.formula_ml)} formula)` +
          (p.target_ml ? `, target ${p.target_ml[0]}–${p.target_ml[1]}` : '') + (proj && p.partial ? `, ~${Math.round(proj)} by midnight` : ''),
      }),
      bars({
        title: 'Breast per day', unit: 'min', projection: pr.breast_min,
        series: [{name: 'left', color: '#7b5ea7', v: (p) => p.breast_left_min}, {name: 'right', color: '#d97a9c', v: (p) => p.breast_right_min}],
        info: (p) => `${num(p.breast_min)} min (left ${num(p.breast_left_min)}, right ${num(p.breast_right_min)})`,
      }),
      bars({
        title: 'Diapers per day', projection: pr.diapers,
        series: [{name: 'wet', color: '#4a7fb5', v: (p) => p.wet_only}, {name: 'wet + dirty', color: 'url(#wet-dirty)', v: (p) => p.wet_and_dirty}, {name: 'dirty', color: '#a5531d', v: (p) => p.dirty_only}],
        info: (p) => `${num(p.diapers)} diapers: ${num(p.wet_only)} wet, ${num(p.wet_and_dirty)} wet + dirty, ${num(p.dirty_only)} dirty`,
      }),
      bars({
        title: 'Feeds per day', projection: pr.feeds,
        series: [{name: 'feeds', color: '#6b6b70', v: (p) => p.feeds}],
        info: (p) => `${num(p.feeds)} feeds` + (p.vomit ? `, ${num(p.vomit)} spit-up${p.vomit === 1 ? '' : 's'}` : ''),
      }),
      data.periods.some((p) => p.longest_night_gap_min != null) ? bars({
        title: 'Longest night stretch', unit: 'h',
        series: [{name: 'between feeds', color: '#5b6fa8', v: (p) => (p.longest_night_gap_min || 0) / 60}],
        note: ' (overlapping 00:00–05:00, from the end of one feed to the start of the next; the bar of a day is the night before it)',
        info: (p) => p.longest_night_gap_min != null ? `longest stretch ${hours(p.longest_night_gap_min)}` : 'no night stretch',
        show: (v) => hours(v * 60),
      }) : null,
    ].filter(Boolean);
    let html = data.viewer ? '<p class="mut">Up to and including yesterday.</p>' : '';
    for (const c of list) {
      html += `<div class="card chart"><h2>${esc(c.title)}</h2>${c.svg}<p class="pick"></p><p class="mut">${c.legend}</p></div>`;
    }
    root.innerHTML = html;
    charts = list.map((c, i) => ({...c, card: root.children[i + (data.viewer ? 1 : 0)]}));
    show();
  }

  // Mark the pick (pinned, or under the mouse) in every chart.
  function show() {
    navState();
    const sel = pinned || hover;
    for (const c of charts) {
      const g = c.card.querySelector('g.sel'), p = c.card.querySelector('.pick');
      g.innerHTML = '';
      for (const el of c.card.querySelectorAll('circle.on')) el.classList.remove('on');
      p.textContent = '';
      if (!sel) continue;
      if (c.mark) c.mark(sel, g);
      if (sel.at) for (const el of c.card.querySelectorAll(`circle[data-at="${sel.at}"]`)) el.classList.add('on');
      p.textContent = c.info(sel) || '';
    }
  }
  const pickOf = (el) => ({a: el.dataset.a, b: el.dataset.b, at: el.dataset.at ? Number(el.dataset.at) : null});
  const same = (x, y) => x && y && x.a === y.a && x.b === y.b && x.at === y.at;
  root.addEventListener('click', (e) => {
    if (swiped) { swiped = false; return; }
    const el = e.target.closest('[data-a]');
    const p = el ? pickOf(el) : null;
    pinned = !p || same(p, pinned) ? null : p;
    hover = null;
    show();
  });
  root.addEventListener('pointerover', (e) => {
    if (e.pointerType !== 'mouse' || pinned) return;
    const el = e.target.closest('[data-a]');
    const p = el ? pickOf(el) : null;
    if (!same(p, hover)) { hover = p; show(); }
  });
  root.addEventListener('pointerleave', () => { if (hover) { hover = null; show(); } });

  async function load() {
    try {
      const r = await fetch('/api/charts' + query(), {cache: 'no-store'});
      if (r.status === 401) { location.reload(); return; }
      const j = await r.json();
      if (!r.ok) throw new Error(j.error || 'HTTP ' + r.status);
      prev = null;
      const n = daysBetween(j.from, j.to);
      const pto = toDay(j.from, -1);
      if (compare && !(j.birth && pto < dateOf(j.birth))) {
        const q = new URLSearchParams({from: toDay(j.from, -n), to: pto, bucket: j.bucket});
        if (root.dataset.as === 'viewer') q.set('as', 'viewer');
        const r2 = await fetch('/api/charts?' + q, {cache: 'no-store'});
        if (r2.ok) prev = await r2.json();
      }
      data = j;
      build();
    } catch (e) {
      if (!data) root.innerHTML = `<div class="card"><p class="warn">Could not load the charts: ${esc(e.message)}</p></div>`;
    }
  }
  liveRefresh = load;
  load();
})();

// Live pages (data-live): reload when the log changes (server-sent events),
// when coming back after a while, and every data-live seconds (if not 0)
// for the times that move with the clock. Changes in quick succession give
// one reload, a second after the last; never while touching, scrolling or
// typing. The page knows the log's version it was made from: on (re)connect
// the server says the current one, so changes missed meanwhile still count.
(() => {
  const b = document.body;
  if (!b.dataset.live || !('EventSource' in window)) return;
  const every = Number(b.dataset.live) * 1000;
  const mine = b.dataset.version;
  let busyUntil = 0, wanted = false, timer = null, hiddenAt = null;
  for (const ev of ['pointerdown', 'touchstart', 'wheel', 'keydown', 'scroll']) {
    addEventListener(ev, () => { busyUntil = Date.now() + 2000; }, {passive: true, capture: true});
  }
  const typing = () => { const a = document.activeElement; return !!a && /^(INPUT|TEXTAREA|SELECT)$/.test(a.tagName); };
  function reload() {
    clearTimeout(timer);
    if (document.hidden) { wanted = true; return; }
    if (Date.now() < busyUntil || typing()) { timer = setTimeout(reload, 1000); return; }
    if (liveRefresh) { wanted = false; liveRefresh(); return; }
    location.reload();
  }
  function soon() { wanted = true; clearTimeout(timer); timer = setTimeout(reload, 1000); }
  const es = new EventSource('/events');
  es.addEventListener('hello', (e) => { if (e.data !== mine) soon(); });
  es.addEventListener('changed', soon);
  if (every > 0) setInterval(() => { if (!document.hidden) reload(); }, every);
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) { hiddenAt = Date.now(); return; }
    if (wanted || (hiddenAt && Date.now() - hiddenAt > 60000)) reload();
  });
})();
