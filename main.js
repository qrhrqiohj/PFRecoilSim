/* an old cached page asked for this: fetch the current one */
window.heal = window.heal || function () {
  if (window.healing) return true;
  var ok = false, k = "recoilsim.heal";
  try { var t = +sessionStorage.getItem(k) || 0; ok = Date.now() - t > 60000; if (ok) sessionStorage.setItem(k, Date.now()); } catch (e) { ok = false; }
  if (!ok) {
    var say = function () {
      if (document.getElementById("healMsg")) return;
      var d = document.createElement("div"); d.id = "healMsg"; d.textContent = "RecoilSim couldn't load all of its files. It may be updating: wait a minute, then refresh (Ctrl+F5).";
      d.style.cssText = "position:fixed;z-index:9999;left:50%;top:24px;transform:translateX(-50%);max-width:90vw;padding:12px 18px;border:1px solid #ff6b6b;border-radius:10px;background:#1a1214;color:#ffd9d9;font:14px system-ui";
      document.body.appendChild(d);
    };
    if (document.body) say(); else addEventListener("DOMContentLoaded", say);
    return false;
  }
  window.healing = true;
  var again = function (u) { return fetch(u, { cache: "reload" }); };
  again(location.href.split("#")[0]).then(function (r) { return r.text(); }).then(function (h) {
    var fs = h.match(/f\/[\w.-]+\.(?:js|css|zip|bin|json|wasm)/g) || [], seen = {};
    return Promise.all(fs.filter(function (f) { return !seen[f] && (seen[f] = 1); }).map(function (f) { return again(new URL(f, document.baseURI)).catch(function () {}); }));
  }).catch(function () {}).then(function () { location.reload(); });
  return true;
};
heal();
