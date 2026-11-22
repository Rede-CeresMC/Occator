(function () {
  var root = document.documentElement;
  var lightCss = document.getElementById('hl-light');
  var darkCss = document.getElementById('hl-dark');

  function applyHighlightTheme() {
    var t = root.dataset.theme;
    if (!t) {
      lightCss.media = '(prefers-color-scheme: light)';
      darkCss.media = '(prefers-color-scheme: dark)';
    } else {
      lightCss.media = t === 'light' ? 'all' : 'not all';
      darkCss.media = t === 'dark' ? 'all' : 'not all';
    }
  }
  applyHighlightTheme();

  document.querySelector('.theme-btn').addEventListener('click', function () {
    var dark = root.dataset.theme
      ? root.dataset.theme === 'dark'
      : matchMedia('(prefers-color-scheme: dark)').matches;
    root.dataset.theme = dark ? 'light' : 'dark';
    try { localStorage.setItem('occator-theme', root.dataset.theme); } catch (e) {}
    applyHighlightTheme();
  });

  // mobile menu
  var menuBtn = document.querySelector('.menu-btn');
  menuBtn.addEventListener('click', function () {
    var open = document.body.classList.toggle('nav-open');
    menuBtn.setAttribute('aria-expanded', open);
  });
  document.querySelector('main').addEventListener('click', function () {
    document.body.classList.remove('nav-open');
  });

  // page filter
  var filter = document.querySelector('.filter');
  filter.addEventListener('input', function () {
    var q = filter.value.trim().toLowerCase();
    document.querySelectorAll('.sidebar li').forEach(function (li) {
      li.style.display = !q || li.textContent.toLowerCase().indexOf(q) >= 0 ? '' : 'none';
    });
  });

  // anchors on headings
  document.querySelectorAll('article h2[id], article h3[id]').forEach(function (h) {
    var a = document.createElement('a');
    a.className = 'anchor';
    a.href = '#' + h.id;
    a.textContent = '#';
    a.setAttribute('aria-hidden', 'true');
    h.appendChild(a);
  });

  // tables scroll on small screens
  document.querySelectorAll('article table').forEach(function (t) {
    var w = document.createElement('div');
    w.className = 'table-wrap';
    t.parentNode.insertBefore(w, t);
    w.appendChild(t);
  });

  // code: highlight + copy button
  var copyLabel = root.lang.indexOf('pt') === 0 ? ['Copiar', 'Copiado'] : ['Copy', 'Copied'];
  document.querySelectorAll('pre > code').forEach(function (code) {
    if (window.hljs) { try { hljs.highlightElement(code); } catch (e) {} }
    var btn = document.createElement('button');
    btn.className = 'copy';
    btn.type = 'button';
    btn.textContent = copyLabel[0];
    btn.addEventListener('click', function () {
      navigator.clipboard.writeText(code.innerText).then(function () {
        btn.textContent = copyLabel[1];
        setTimeout(function () { btn.textContent = copyLabel[0]; }, 1400);
      });
    });
    code.parentNode.appendChild(btn);
  });

  // "on this page": highlight the current section
  var links = document.querySelectorAll('.toc a');
  if (links.length && 'IntersectionObserver' in window) {
    var byId = {};
    links.forEach(function (a) { byId[a.getAttribute('href').slice(1)] = a; });
    var obs = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting) {
          links.forEach(function (a) { a.classList.remove('active'); });
          var a = byId[e.target.id];
          if (a) a.classList.add('active');
        }
      });
    }, { rootMargin: '-60px 0px -70% 0px' });
    document.querySelectorAll('article h2[id]').forEach(function (h) { obs.observe(h); });
  }
})();
