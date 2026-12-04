/* Hosted build only: the live user count and total visits at the bottom of the ? help.
   The site has no server, so both come from free public services:
   - visits: a counter at abacus.jasoncameron.dev, one hit per browser session
   - live users: every open page says "still here" on a public MQTT broker now and then,
     and counts the others it hears. All that's sent is a random ID that means nothing
     anywhere else; setups, edits and settings are never sent.
   If either can't be reached the number just isn't shown. */
(function () {
  "use strict";
  const ROOM = "28fe12f4d56c6bf9", BEAT = 40000, GONE = 140000, MAX_IDS = 5000;
  const BROKER = "wss://broker.emqx.io:8084/mqtt";
  const shown = { live: null, visits: null };
  const $ = (id) => document.getElementById(id);
  function draw() {
    const el = $("siteVisitors");
    if (!el) return;
    const n = (v) => v.toLocaleString(), bits = [];
    if (shown.live !== null) bits.push(`<span><i class="live-dot"></i><b>${n(shown.live)}</b> online now</span>`);
    if (shown.visits !== null) bits.push(`<span><b>${n(shown.visits)}</b> total visits</span>`);
    el.innerHTML = bits.join("");
    el.classList.toggle("hidden", !bits.length);
  }
  // copies of the site running on someone's computer don't count
  if (location.protocol !== "https:") return;

  /* ---------------------------------------------------------------- total visits */
  const get = (s, k) => { try { return s.getItem(k); } catch (e) { return null; } };
  const put = (s, k, v) => { try { s.setItem(k, v); } catch (e) { /* storage unavailable */ } };
  const counted = get(sessionStorage, "recoilsim.visit") === "1";
  fetch(`https://abacus.jasoncameron.dev/${counted ? "get" : "hit"}/${ROOM}/visits`, { referrerPolicy: "no-referrer", credentials: "omit" })
    .then((r) => (r.ok ? r.json() : null))
    .then((j) => {
      if (!j || !Number.isFinite(+j.value)) return;
      put(sessionStorage, "recoilsim.visit", "1");
      shown.visits = +j.value; draw();
    }).catch(() => {});

  /* ---------------------------------------------------------------- live users (MQTT 3.1.1, the little of it needed) */
  const rand = () => Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => b.toString(16).padStart(2, "0")).join("");
  let me = get(localStorage, "recoilsim.visitor");   // one ID per browser: several tabs are one user
  if (!/^[0-9a-f]{16}$/.test(me || "")) { me = rand(); put(localStorage, "recoilsim.visitor", me); }
  const seen = new Map(), enc = new TextEncoder(), dec = new TextDecoder(), TOPIC = `r/${ROOM}/p`;
  const str = (s) => { const b = enc.encode(s); return [b.length >> 8, b.length & 255, ...b]; };
  const packet = (type, body) => { const len = []; let n = body.length; do { let d = n % 128; n = Math.floor(n / 128); if (n) d |= 128; len.push(d); } while (n); return new Uint8Array([type, ...len, ...body]); };
  let ws = null, up = false, tries = 0, lastSent = 0, replyTimer = null;
  function say(kind) {
    if (!up || ws.readyState !== 1) return;
    lastSent = Date.now();
    ws.send(packet(0x30, [...str(TOPIC), ...enc.encode(kind + me)]));   // "+" just arrived, "=" still here
  }
  function count() {
    const now = Date.now();
    for (const [id, t] of seen) if (now - t > GONE) seen.delete(id);
    shown.live = up ? seen.size + (seen.has(me) ? 0 : 1) : null;
    draw();
  }
  function heard(msg) {
    // anyone can write to a public broker: only well-formed IDs count
    if (!/^[+=][0-9a-f]{16}$/.test(msg)) return;
    const id = msg.slice(1);
    if (!seen.has(id) && seen.size >= MAX_IDS) return;
    seen.set(id, Date.now());
    // someone new: tell them we're here, spread out so not everyone answers at once
    if (msg[0] === "+" && id !== me && !replyTimer && Date.now() - lastSent > 5000) replyTimer = setTimeout(() => { replyTimer = null; say("="); }, 300 + Math.random() * Math.min(20000, 2000 + seen.size * 100));
    count();
  }
  function read(buf) {
    let i = 0;
    while (i < buf.length) {
      const type = buf[i++] >> 4;
      let len = 0, mul = 1, b;
      do { b = buf[i++]; len += (b & 127) * mul; mul *= 128; } while (b & 128 && i < buf.length);
      const body = buf.subarray(i, i + len);
      i += len;
      if (type === 2 && body[1] === 0) { ws.send(packet(0x82, [0, 1, ...str(TOPIC), 0])); }
      else if (type === 9) { up = true; tries = 0; say("+"); count(); }
      else if (type === 3) { const n = (body[0] << 8) | body[1]; heard(dec.decode(body.subarray(2 + n))); }
    }
  }
  function connect() {
    try { ws = new WebSocket(BROKER, ["mqtt"]); } catch (e) { return; }
    ws.binaryType = "arraybuffer";
    ws.onopen = () => ws.send(packet(0x10, [...str("MQTT"), 4, 2, 0, 120, ...str(`v${rand()}`)]));
    ws.onmessage = (e) => { try { read(new Uint8Array(e.data)); } catch (err) { /* not for us */ } };
    ws.onclose = () => {
      up = false; count();
      if (tries++ < 6) setTimeout(connect, Math.min(120000, 4000 * 2 ** tries));
    };
  }
  connect();
  setInterval(() => { say("="); count(); }, BEAT);
  document.addEventListener("visibilitychange", () => { if (!document.hidden) { if (Date.now() - lastSent > 15000) say("="); if (ws && ws.readyState === 3 && tries >= 6) { tries = 0; connect(); } } });
})();
