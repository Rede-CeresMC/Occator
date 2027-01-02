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
  if (menuBtn) menuBtn.addEventListener('click', function () {
    var open = document.body.classList.toggle('nav-open');
    menuBtn.setAttribute('aria-expanded', open);
  });
  document.querySelector('main').addEventListener('click', function () {
    document.body.classList.remove('nav-open');
  });

  // page filter
  var filter = document.querySelector('.filter');
  if (filter) filter.addEventListener('input', function () {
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
    if (t.parentNode.classList.contains('table-wrap')) return;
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

  // the plugins: search, category and order
  var tiles = document.getElementById('tiles');
  if (tiles) {
    var all = Array.prototype.slice.call(tiles.children);
    var find = document.getElementById('find'), sort = document.getElementById('sort'), none = document.getElementById('none');
    var cats = document.querySelectorAll('.cats button'), cat = '';
    var plain = function (t) { return t.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, ''); };
    var show = function () {
      var words = plain(find.value).split(/\s+/).filter(Boolean), seen = 0;
      all.forEach(function (t) {
        var text = plain(t.dataset.t);
        var ok = (!cat || t.dataset.c === cat) && words.every(function (w) { return text.indexOf(w) >= 0; });
        t.hidden = !ok;
        if (ok) seen++;
      });
      if (!all.length) none.textContent = none.dataset.empty;
      none.hidden = seen > 0;
    };
    var order = function () {
      var k = sort.value;
      all.sort(function (a, b) { return k === 'u' ? (b.dataset.u > a.dataset.u ? 1 : b.dataset.u < a.dataset.u ? -1 : 0) : b.dataset[k] - a.dataset[k]; });
      all.forEach(function (t) { tiles.appendChild(t); });
    };
    find.addEventListener('input', show);
    sort.addEventListener('change', order);
    cats.forEach(function (b) {
      b.addEventListener('click', function () {
        cat = b.dataset.c;
        cats.forEach(function (o) { o.setAttribute('aria-pressed', o === b); });
        show();
      });
    });
    order();
    show();
  }

  // the download for this computer comes marked
  var os = /Windows/.test(navigator.userAgent) ? 'windows' : /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent) ? 'linux' : '';
  var mine = os && document.querySelector('[data-os="' + os + '"]');
  if (mine) mine.classList.add('yours');

  // tabs
  document.querySelectorAll('[role="tablist"]').forEach(function (list) {
    var tabs = Array.prototype.slice.call(list.children);
    var pick = function (tab) {
      tabs.forEach(function (t) {
        var on = t === tab;
        t.setAttribute('aria-selected', on);
        t.tabIndex = on ? 0 : -1;
        document.getElementById(t.getAttribute('aria-controls')).hidden = !on;
      });
    };
    tabs.forEach(function (t, i) {
      t.tabIndex = i ? -1 : 0;
      t.addEventListener('click', function () { pick(t); });
      t.addEventListener('keydown', function (e) {
        var to = e.key === 'ArrowRight' ? i + 1 : e.key === 'ArrowLeft' ? i - 1 : -1;
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        to = tabs[(to + tabs.length) % tabs.length];
        pick(to);
        to.focus();
      });
    });
  });

  // the page of a plugin: one part at a time, and a search in all of them
  var look = document.getElementById('look');
  if (look) {
    var pieces = Array.prototype.slice.call(document.querySelectorAll('.piece'));
    var menu = document.querySelectorAll('.plug-nav a');
    var article = document.querySelector('.plug-body article');
    var clean = function (t) { return t.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, ''); };
    var open = function (id, go) {
      var piece = pieces.filter(function (p) { return p.id === id; })[0] || pieces[0];
      pieces.forEach(function (p) {
        p.classList.toggle('on', p === piece);
        p.querySelectorAll('.cmds tr').forEach(function (r) { r.hidden = false; });
      });
      article.classList.remove('searching');
      document.getElementById('nothing').hidden = true;
      menu.forEach(function (a) {
        var on = decodeURIComponent(a.hash.slice(1)) === piece.id;
        if (on) { a.setAttribute('aria-current', 'true'); a.scrollIntoView({ block: 'nearest', inline: 'nearest' }); } else a.removeAttribute('aria-current');
      });
      if (go) window.scrollTo(0, document.querySelector('.plug-body').offsetTop - document.querySelector('.top').offsetHeight + 1);
    };
    var here = function () { return decodeURIComponent(location.hash.slice(1)); };
    window.addEventListener('hashchange', function () { look.value = ''; open(here(), true); });
    document.querySelectorAll('.plug-body a[href^="#"]').forEach(function (a) {
      a.addEventListener('click', function () { if (a.hash === location.hash) { look.value = ''; open(here(), true); } });
    });
    if (here()) open(here(), false);
    look.addEventListener('input', function () {
      var words = clean(look.value).replace(/^\/+/, '').split(/\s+/).filter(Boolean), seen = 0;
      if (!words.length) { open(here(), false); return; }
      article.classList.add('searching');
      menu.forEach(function (a) { a.removeAttribute('aria-current'); });
      var fits = function (el) { var t = clean(el.textContent); return words.every(function (w) { return t.indexOf(w) >= 0; }); };
      pieces.forEach(function (p) {
        var rows = p.querySelectorAll('.cmds tbody tr'), found = 0;
        rows.forEach(function (r) {
          var ok = fits(r);
          r.hidden = !ok;
          if (ok) found++;
        });
        var on = rows.length ? found > 0 : false;
        p.classList.toggle('on', on);
        if (on) seen++;
      });
      if (!seen) pieces.forEach(function (p) { if (fits(p)) { p.classList.add('on'); seen++; } });
      document.getElementById('nothing').hidden = seen > 0;
    });
  }

  // an example of a command: one click copies it
  document.querySelectorAll('.cmds td:nth-child(3) code').forEach(function (c) {
    c.title = copyLabel[0];
    c.addEventListener('click', function () {
      navigator.clipboard.writeText(c.textContent).then(function () {
        c.classList.add('done');
        setTimeout(function () { c.classList.remove('done'); }, 900);
      });
    });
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
