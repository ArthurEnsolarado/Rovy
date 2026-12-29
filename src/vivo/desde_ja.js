(() => {
  // Anota, desde o começo da página, todo endereço que cada vídeo teve: o player do site costuma
  // trocar o do post pelo do anúncio antes de dar tempo de olhar.
  if (window !== top) return;
  const h = window.__rovyHist = new Map();
  const nota = (e, s) => {
    const v = e.tagName === 'VIDEO' ? e : e.tagName === 'SOURCE' && e.parentElement?.tagName === 'VIDEO' ? e.parentElement : null;
    if (!v || !s || v.__rovyNosso) return;
    const l = h.get(v) || [];
    if (l.length < 20 && !l.includes(s)) h.set(v, [...l, s]);
  };
  new MutationObserver(ms => {
    for (const m of ms) {
      if (m.type === 'attributes') { nota(m.target, m.oldValue); nota(m.target, m.target.getAttribute('src')) }
      for (const n of m.addedNodes) if (n.nodeType === 1)
        for (const e of [n, ...n.querySelectorAll('video,source')]) nota(e, e.getAttribute('src'));
    }
  }).observe(document, { childList: true, subtree: true, attributes: true, attributeOldValue: true, attributeFilter: ['src'] });
})()
