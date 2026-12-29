(() => {
  // Roda em cada quadro da página; só interessa o do player do YouTube. Fica o vídeo, sem botões,
  // título nem sugestões por cima: ninguém clica num papel de parede.
  if (!/(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname) || !location.pathname.startsWith('/embed/')) return;
  const s = new CSSStyleSheet();
  s.replaceSync(`
    html, body { background: #000 !important }
    body * { visibility: hidden !important }
    video { visibility: visible !important }
    #rovy-quadro { position: fixed; z-index: 2147483647; transition: opacity .25s; pointer-events: none }
  `);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, s];

  const lista = new URLSearchParams(location.search).get('listType') === 'playlist';
  const anuncio = () => !!document.querySelector('.ad-showing');
  // Anúncio no meio do papel: fica a capa do vídeo por cima, sem som, até ele acabar.
  let tampa, eraMudo = false;
  setInterval(() => {
    const v = document.querySelector('video'), ad = anuncio();
    if (ad && !tampa) {
      tampa = document.createElement('div');
      tampa.id = 'rovy-quadro';
      const id = location.pathname.split('/')[2] || '';
      Object.assign(tampa.style, { inset: 0, background: `#000 url(https://i.ytimg.com/vi/${encodeURIComponent(id)}/hqdefault.jpg) center/cover` });
      document.documentElement.append(tampa);
      eraMudo = !!v?.muted;
    }
    if (ad && v) v.muted = true;
    if (!ad && tampa) { tampa.remove(); tampa = null; if (v) v.muted = eraMudo }
  }, 100);
  let voltando = false, marcado = 0;
  // Volta ao começo antes do fim, porque no fim o player descarrega o vídeo. O último quadro
  // fica por cima até o primeiro estar pronto.
  function volta(v) {
    if (voltando) return;
    voltando = true;
    const c = document.createElement('canvas'), r = v.getBoundingClientRect();
    c.id = 'rovy-quadro';
    Object.assign(c, { width: v.videoWidth, height: v.videoHeight });
    Object.assign(c.style, { left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
    try { c.getContext('2d').drawImage(v, 0, 0); document.documentElement.append(c) } catch {}
    let foi = false;
    const sai = () => {
      if (foi) return;
      foi = true; voltando = false;
      c.style.opacity = 0;
      setTimeout(() => c.remove(), 300);
    };
    v.addEventListener('seeked', () => v.requestVideoFrameCallback(sai), { once: true });
    setTimeout(sai, 4000);
    v.currentTime = 0;
    v.play().catch(() => {});
  }
  const pronto = v => v && v.duration > 1 && isFinite(v.duration) && !anuncio();
  document.addEventListener('timeupdate', ({ target: v }) => {
    if (lista || marcado || !pronto(v)) return;
    const falta = (v.duration - v.currentTime) / v.playbackRate;
    if (falta > .8) return;
    marcado = setTimeout(() => {
      marcado = 0;
      if (!v.paused && pronto(v) && v.duration - v.currentTime < 1.5 * v.playbackRate) volta(v);
    }, Math.max(0, falta * 1000 - 120));
  }, true);

  // dois monitores são dois players: o primeiro diz a hora e os outros acompanham
  setInterval(() => {
    const v = document.querySelector('video');
    if (pronto(v) && !v.paused && !voltando) parent.postMessage({ rovy: 'hora', t: v.currentTime }, '*');
  }, 500);
  let pulo = 0;
  addEventListener('message', ({ source, data: d }) => {
    const v = document.querySelector('video');
    if (source !== parent || d?.rovy !== 'segue' || !pronto(v) || v.paused || voltando || lista) return;
    let f = d.t - v.currentTime;
    if (Math.abs(f) > v.duration / 2) f -= Math.sign(f) * v.duration;
    if (Math.abs(f) > 2) {
      if (Date.now() - pulo > 8000) { pulo = Date.now(); v.currentTime = Math.min(d.t + .3, v.duration - 1) }
    } else v.playbackRate = d.vel * (Math.abs(f) > .06 ? 1 + Math.max(-.2, Math.min(.2, f * .5)) : 1);
  });
})()
