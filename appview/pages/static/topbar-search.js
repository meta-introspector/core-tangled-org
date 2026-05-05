(function () {
  if (window._navSearchReady) return;
  window._navSearchReady = true;

  var scrollY = 0;
  var vvListener = null;
  var mobileResultsTouchLock = null;

  function updateOverlayHeight() {
    var overlay = document.getElementById('mobile-search-overlay');
    if (!overlay) return;
    var vv = window.visualViewport;
    var layoutH = window.innerHeight;
    var visH = vv ? vv.height : layoutH;
    overlay.style.height = layoutH + 'px';
    overlay.style.top = '0px';
    var spacer = document.getElementById('mobile-search-spacer');
    if (spacer) spacer.style.height = Math.max(0, layoutH - visH) + 'px';
  }

  function openMobile() {
    var overlay = document.getElementById('mobile-search-overlay');
    if (!overlay) return;
    if (overlay.classList.contains('opacity-100')) return;
    overlay.classList.remove('opacity-0', 'pointer-events-none');
    overlay.classList.add('opacity-100', 'pointer-events-auto');
    overlay.setAttribute('aria-hidden', 'false');
    scrollY = window.scrollY;
    document.body.style.position = 'fixed';
    document.body.style.top = '-' + scrollY + 'px';
    document.body.style.width = '100%';
    updateOverlayHeight();
    if (window.visualViewport) {
      vvListener = updateOverlayHeight;
      window.visualViewport.addEventListener('resize', vvListener);
    }
    var input = document.getElementById('mobile-search-input');
    if (input) input.focus({ preventScroll: true });
    var results = document.getElementById('mobile-search-results');
    if (results && !mobileResultsTouchLock) {
      mobileResultsTouchLock = function (e) { e.preventDefault(); };
      results.addEventListener('touchmove', mobileResultsTouchLock, { passive: false });
    }
  }

  function closeMobile() {
    var overlay = document.getElementById('mobile-search-overlay');
    if (!overlay) return;
    overlay.classList.remove('opacity-100', 'pointer-events-auto');
    overlay.classList.add('opacity-0', 'pointer-events-none');
    overlay.setAttribute('aria-hidden', 'true');
    overlay.style.height = '';
    overlay.style.top = '';
    var spacer = document.getElementById('mobile-search-spacer');
    if (spacer) { spacer.style.height = ''; spacer.classList.add('hidden'); }
    if (window.visualViewport && vvListener) {
      window.visualViewport.removeEventListener('resize', vvListener);
      vvListener = null;
    }
    document.body.style.position = '';
    document.body.style.top = '';
    document.body.style.width = '';
    window.scrollTo(0, scrollY);
    var input = document.getElementById('mobile-search-input');
    if (input) { input.value = ''; input.blur(); }
    var results = document.getElementById('mobile-search-results');
    if (results) results.innerHTML = '';
  }

  function clearDesktop() {
    var r = document.getElementById('topbar-search-results');
    if (r) r.innerHTML = '';
    var b = document.getElementById('topbar-search-box');
    if (b) { b.classList.add('rounded'); b.classList.remove('rounded-t'); }
  }

  function submitFromInput(input) {
    var v = input.value.trim();
    if (v) window.location.href = '/search?q=' + encodeURIComponent(v);
  }

  document.addEventListener('click', function (e) {
    var t = e.target.closest('[data-action]');
    if (t) {
      var a = t.getAttribute('data-action');
      if (a === 'open-mobile-search') { e.preventDefault(); openMobile(); return; }
      if (a === 'close-mobile-search') { e.preventDefault(); closeMobile(); return; }
    }
    var c = document.getElementById('topbar-search-container');
    if (c && !c.contains(e.target)) clearDesktop();
  });

  // Defer so a click on a result fires before results are cleared.
  document.addEventListener('focusout', function (e) {
    var c = document.getElementById('topbar-search-container');
    if (c && c.contains(e.target) && !c.contains(e.relatedTarget)) {
      setTimeout(clearDesktop, 0);
    }
  });

  document.addEventListener('htmx:afterSwap', function (e) {
    var t = e.detail.target;
    if (!t) return;
    if (t.id === 'topbar-search-results') {
      var b = document.getElementById('topbar-search-box');
      var open = t.children.length > 0;
      if (b) { b.classList.toggle('rounded', !open); b.classList.toggle('rounded-t', open); }
      return;
    }
    if (t.id === 'mobile-search-results') {
      if (mobileResultsTouchLock) {
        t.removeEventListener('touchmove', mobileResultsTouchLock);
        mobileResultsTouchLock = null;
      }
      var spacer = document.getElementById('mobile-search-spacer');
      if (!spacer) return;
      var hasResults = !!t.querySelector('[data-results-footer]');
      spacer.classList.toggle('hidden', !hasResults);
    }
  });

  document.addEventListener('keydown', function (e) {
    var input = document.getElementById('topbar-search-input');
    var results = document.getElementById('topbar-search-results');
    var mobileOverlay = document.getElementById('mobile-search-overlay');
    var mobileInput = document.getElementById('mobile-search-input');
    var active = document.activeElement;

    if ((e.metaKey || e.ctrlKey) && e.key === 'k') {
      e.preventDefault();
      if (input) { input.focus(); input.select(); }
      return;
    }

    if (e.key === 'Enter') {
      if (active === input) { e.preventDefault(); submitFromInput(input); return; }
      if (active === mobileInput) { e.preventDefault(); submitFromInput(mobileInput); return; }
    }

    if (e.key === 'Escape') {
      if (mobileOverlay && !mobileOverlay.classList.contains('opacity-0')) {
        e.preventDefault();
        closeMobile();
        return;
      }
      if (input) {
        var ls = results ? Array.from(results.querySelectorAll('[data-nav-result]')) : [];
        if (active === input || ls.indexOf(active) >= 0) {
          e.preventDefault();
          clearDesktop();
          input.blur();
        }
      }
    }

    if (!input || !results) return;
    var links = Array.from(results.querySelectorAll('[data-nav-result]'));
    var inInput = active === input;
    var idx = links.indexOf(active);

    if (e.key === 'ArrowDown') {
      if (inInput && links.length) { e.preventDefault(); links[0].focus(); }
      else if (idx >= 0 && idx < links.length - 1) { e.preventDefault(); links[idx + 1].focus(); }
    }

    if (e.key === 'ArrowUp') {
      if (idx === 0) { e.preventDefault(); input.focus(); }
      else if (idx > 0) { e.preventDefault(); links[idx - 1].focus(); }
    }
  });
})();
