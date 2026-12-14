// The page's only script: copy buttons and the ⌃⌘N demo.

const clearTimers = new Map<HTMLElement, number>();

function announce(status: HTMLElement | null, message: string, clearAfter = true) {
  if (!status) return;
  status.textContent = message;
  clearTimeout(clearTimers.get(status));
  if (clearAfter) clearTimers.set(status, window.setTimeout(() => (status.textContent = ''), 2000));
}

// The legacy path: copy from an off-screen textarea with execCommand.
function copyWithSelection(value: string): boolean {
  const active = document.activeElement as HTMLElement | null;
  const area = document.createElement('textarea');
  area.value = value;
  area.readOnly = true;
  area.className = 'visually-hidden';
  document.body.append(area);
  area.select();
  let copied = false;
  try {
    copied = document.execCommand('copy');
  } catch {
    copied = false;
  }
  area.remove();
  active?.focus();
  return copied;
}

function selectText(element: Element): boolean {
  const selection = window.getSelection();
  if (!selection) return false;
  const range = document.createRange();
  range.selectNodeContents(element);
  selection.removeAllRanges();
  selection.addRange(range);
  return true;
}

async function copy(value: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(value);
    return true;
  } catch {
    return copyWithSelection(value);
  }
}

for (const button of document.querySelectorAll<HTMLButtonElement>('[data-copy]')) {
  button.addEventListener('click', async () => {
    const status = button.dataset.status ? document.getElementById(button.dataset.status) : null;
    const value = button.dataset.copy ?? '';
    if (await copy(value)) {
      announce(status, `Copied ${value}`);
      return;
    }
    // Both copy paths failed: select the text so ⌘C copies it. The command
    // is selected in place; a result's full value is shown and selected in
    // the status line. These messages stay until the next click.
    let source = button.dataset.select ? document.getElementById(button.dataset.select) : null;
    if (!source && status) {
      announce(status, 'Press ⌘C to copy ', false);
      source = document.createElement('span');
      source.textContent = value;
      status.append(source);
    } else if (source) {
      announce(status, 'Selected. Press ⌘C to copy.', false);
    }
    if (!source || !selectText(source)) {
      announce(status, 'Copying is blocked in this browser. Select the text instead.', false);
    }
  });
}

const desk = document.querySelector<HTMLElement>('[data-desk]');
const toggle = document.querySelector<HTMLButtonElement>('[data-summon]');
const panel = desk?.querySelector<HTMLElement>('.desk__panel');
if (desk && toggle && panel) {
  const setOpen = (open: boolean) => {
    desk.dataset.open = String(open);
    toggle.setAttribute('aria-pressed', String(open));
    // A hidden note leaves the accessibility tree and the tab order too.
    panel.inert = !open;
    if (open) panel.removeAttribute('aria-hidden');
    else panel.setAttribute('aria-hidden', 'true');
  };
  const press = () => {
    toggle.classList.add('is-pressing');
    setTimeout(() => toggle.classList.remove('is-pressing'), 140);
  };
  toggle.addEventListener('click', () => setOpen(desk.dataset.open !== 'true'));

  // With motion allowed, the note starts hidden and is summoned once the
  // demo scrolls into view. Otherwise it simply stays open.
  const motion = window.matchMedia('(prefers-reduced-motion: no-preference)').matches;
  if (motion && 'IntersectionObserver' in window) {
    setOpen(false);
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return;
        observer.disconnect();
        setTimeout(() => {
          press();
          setTimeout(() => setOpen(true), 120);
        }, 350);
      },
      { threshold: 0.6 },
    );
    observer.observe(desk);
  }
}
