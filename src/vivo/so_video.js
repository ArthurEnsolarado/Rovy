(() => {
  // Acha o maior vídeo da página, mesmo dentro de componentes fechados em sombra, e deixa só ele.
  const todos = (raiz, v = []) => {
    for (const e of raiz.querySelectorAll('*')) {
      if (e.tagName === 'VIDEO') v.push(e);
      if (e.shadowRoot) todos(e.shadowRoot, v);
    }
    return v;
  };
  const area = e => { const r = e.getBoundingClientRect(); return r.width * r.height };
  // o próprio YouTube diz quando não vai tocar (idade, login, país): não adianta esperar
  const ok = window.ytInitialPlayerResponse?.playabilityStatus?.status;
  if (ok && ok !== 'OK') return 'negado';
  // Quanto um endereço parece ser o do post, e não anúncio nem vizinho.
  const casa = h => h.split('.').slice(-2).join('.');
  const numero = (location.href.match(/\d{4,}/g) || []).sort((a, b) => b.length - a.length)[0];
  const isca = /(^|[^a-z])(ads?|advert\w*|banner|sponsor\w*|promo\w*|popup|popunder|preroll|vast)([^a-z]|$)/i;
  const url = s => { try { const u = new URL(s, location.href); return /^https?:$/.test(u.protocol) ? u : null } catch { return null } };
  const vale = (u, e) => {
    let n = casa(u.hostname) === casa(location.hostname) ? 2 : 0;
    if (numero && u.href.includes(numero)) n += 4;
    if (isca.test(u.pathname)) n -= 8;
    for (let p = e; p && p !== document.body; p = p.parentElement) {
      if (isca.test(p.id + ' ' + (p.getAttribute('class') || ''))) n -= 8;
      if (p !== e && p.tagName === 'A' && url(p.href) && casa(url(p.href).hostname) !== casa(location.hostname)) n -= 8;
    }
    return n;
  };
  const alt = s => parseInt((s.getAttribute('size') || s.getAttribute('res') || s.getAttribute('label') || s.getAttribute('title') || '').match(/\d{3,4}/)?.[0] || 0);
  const ehFilme = u => /\.(mp4|webm|m4v)\/?$/i.test(u.pathname), ehGif = u => /\.gif$/i.test(u.pathname);
  // Os arquivos que a página declara. O player do site põe anúncio antes deles, no mesmo elemento;
  // por isso o que vale é o endereço escrito, tocado num elemento nosso.
  const arquivos = () => {
    const l = [];
    const poe = (s, e, mais, a = 0) => {
      const u = s && url(s);
      if (u && (ehFilme(u) || ehGif(u))) l.push({ u: u.href, n: vale(u, e) + mais, a, gif: ehGif(u) });
    };
    for (const e of todos(document)) if (!e.__rovyNosso) {
      for (const x of e.querySelectorAll('source')) poe(x.getAttribute('src'), e, 1, alt(x));
      // e os que ele já teve; o primeiro vem antes
      for (const s of window.__rovyHist?.get(e) || [e.getAttribute('src')]) poe(s, e, 1);
    }
    for (const e of document.querySelectorAll('a[href]'))
      if (/original|download|baixar|\b(720|1080|1440|2160)p/i.test(e.textContent + e.className)) poe(e.href, e, 3);
    for (const e of document.querySelectorAll('[data-file-url]:not(article)')) poe(e.dataset.fileUrl, e, 3);
    for (const e of document.querySelectorAll('meta[property^="og:video"]')) poe(e.content, e, 3);
    const ruins = window.__rovyRuins || [];
    return l.filter(x => x.n >= 3 && !ruins.includes(x.u)).sort((a, b) => a.gif - b.gif || b.n - a.n || b.a - a.a);
  };
  const yt = /(^|\.)youtube\.com$/.test(location.hostname);
  const anuncio = yt && !!document.querySelector('.ad-showing');
  const vezes = window.__rovyN = (window.__rovyN || 0) + 1;
  let v = window.__rovyV;
  if (!v || !v.isConnected) {
    const f = yt ? null : arquivos()[0];
    if (f) {
      v = document.createElement(f.gif ? 'img' : 'video');
      v.__rovyNosso = true;
      Object.assign(v, f.gif ? {} : { muted: true, autoplay: true, loop: true, playsInline: true });
      // não abriu? o próximo da fila, e no fim o player da página
      v.onerror = () => { (window.__rovyRuins ??= []).push(f.u); v.remove() };
      v.src = f.u;
      document.documentElement.append(v);
    } else {
      const nota = e => { const u = url(e.currentSrc || e.src); return u ? vale(u, e) : vale(new URL(location.origin), e) };
      const l = todos(document).filter(e => e.readyState > 0 || e.src || e.querySelector('source')).map(e => ({ e, n: nota(e), a: area(e) }));
      const m = l.sort((a, b) => b.n - a.n || b.a - a.a)[0];
      // só há vídeo de fora: pode ser o anúncio, que costuma chegar antes. Dá um tempo ao outro
      if (!m || m.n < 0 || m.n < 2 && vezes < 6) return 'procurando';
      v = m.e;
      // num site qualquer, só vale o vídeo que domina a página; um enfeite não toma a tela
      if (@SITE@ && area(v) < innerWidth * innerHeight * .15) return 'procurando';
    }
    window.__rovyV = v;
  }
  if (!window.__rovyCss) {
    // o que abre por cima também some: faixa, janela de anúncio, aviso
    window.__rovyCss = new CSSStyleSheet();
    window.__rovyCss.replaceSync('html body *, html > *:not(body) { visibility: hidden !important }');
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, window.__rovyCss];
  }
  const poe = (e, o) => { for (const k in o) if (e.style.getPropertyValue(k) !== o[k]) e.style.setProperty(k, o[k], 'important') };
  poe(document.documentElement, { visibility: 'hidden', background: '#000', overflow: 'hidden' });
  poe(document.body, { visibility: 'hidden', background: '#000' });
  // quem está em volta não pode prender, cortar nem apagar o vídeo
  for (let e = v.parentNode; e && e !== document; e = e.parentNode || e.host) {
    if (e.style && e !== document.body && e !== document.documentElement)
      poe(e, { transform: 'none', filter: 'none', perspective: 'none', contain: 'none', 'container-type': 'normal', 'will-change': 'auto',
        'backdrop-filter': 'none', 'clip-path': 'none', overflow: 'visible', opacity: '1', 'z-index': 'auto', 'content-visibility': 'visible' });
  }
  poe(v, { position: 'fixed', left: '0', top: '0', width: '100vw', height: '100vh', 'max-width': 'none', 'max-height': 'none', margin: '0',
    transform: 'none', visibility: 'visible', opacity: anuncio ? '0' : '1', 'z-index': '2147483647', background: '#000', 'object-fit': '@ENCAIXE@' });
  // outro vídeo da mesma página não fala por cima
  for (const o of todos(document)) if (o !== v) { o.muted = true; if (!o.paused) o.pause() }
  if (v.tagName === 'IMG') return v.complete && v.naturalWidth ? 'tocando' : 'abrindo';
  // no YouTube o anúncio passa no mesmo vídeo: sem imagem nem som até ele acabar
  if (anuncio) { if (!v.muted) v.__rovyMudo = v.muted = true; return 'anuncio' }
  if (v.__rovyMudo) v.__rovyMudo = v.muted = false;
  v.loop = true;
  if (!window.__rovyParado && v.paused) { v.muted = true; v.play().catch(() => {}) }
  // pronto é quando ele anda de verdade: antes disso ainda é tela preta
  v.__rovy0 ??= v.currentTime;
  // e o YouTube ainda redesenha a página uma vez logo depois: espera passar
  if (Math.abs(v.currentTime - v.__rovy0) > .3) v.__rovyT ??= Date.now();
  // dois monitores são dois players: o segundo acompanha a hora do primeiro
  const alvo = @ALVO@;
  if (alvo !== null && !v.paused && v.duration > 1) {
    let f = alvo - v.currentTime;
    if (Math.abs(f) > v.duration / 2) f -= Math.sign(f) * v.duration;
    if (Math.abs(f) > 2) {
      if (Date.now() - (v.__rovyPulo || 0) > 8000) { v.__rovyPulo = Date.now(); v.currentTime = alvo }
    } else v.playbackRate = @VEL@ * (Math.abs(f) > .06 ? 1 + Math.max(-.2, Math.min(.2, f * .5)) : 1);
  }
  const hora = v.paused ? '' : '|' + v.currentTime;
  return (v.readyState > 2 && v.videoWidth && Date.now() - v.__rovyT > 1500 ? 'tocando' : 'abrindo') + hora;
})()
