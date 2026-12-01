// The WebView's own accelerator keys are off natively. This covers what still
// reaches the page, such as F11 and Ctrl+wheel zoom.
const blockedKeys = new Set(['F1', 'F3', 'F5', 'F7', 'F11', 'F12', 'BrowserBack', 'BrowserForward', 'BrowserRefresh', 'BrowserSearch']);
const blockedCtrl = new Set(['f', 'g', 'h', 'j', 'n', 'o', 'p', 'r', 's', 't', 'u', '+', '-', '=', '0']);

export function lockDownPage() {
  window.addEventListener(
    'keydown',
    (e) => {
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      const ctrl = e.ctrlKey || e.metaKey;
      if (
        blockedKeys.has(e.key) ||
        (ctrl && blockedCtrl.has(key)) ||
        (ctrl && e.shiftKey && ['i', 'j', 'c'].includes(key)) ||
        (e.altKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight'))
      ) {
        e.preventDefault();
      }
    },
    { capture: true },
  );
  window.addEventListener('wheel', (e) => e.ctrlKey && e.preventDefault(), { passive: false });
  window.addEventListener('contextmenu', (e) => e.preventDefault());
  window.addEventListener('dragstart', (e) => e.preventDefault());
}
