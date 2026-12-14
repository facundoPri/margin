// A click on a result in the sums table copies it at full precision, as a click on a result does in
// the app; the Terminal command in the install section copies the same way. The section's status
// line says what was copied, or that the browser refused.
let last: HTMLElement | undefined;
let timer = 0;

for (const button of document.querySelectorAll<HTMLButtonElement>('button[data-copy]')) {
  button.addEventListener('click', async () => {
    const value = button.dataset.copy ?? '';
    const status = button.closest('section')?.querySelector<HTMLElement>('[data-copy-status]');
    let copied = true;
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      copied = false;
    }
    last?.classList.remove('is-copied');
    button.classList.toggle('is-copied', copied);
    last = button;
    if (status) status.textContent = copied ? `Copied ${value}` : 'The browser blocked the clipboard. Select the text and copy it by hand.';
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      button.classList.remove('is-copied');
      if (status) status.textContent = '';
    }, 4000);
  });
}
