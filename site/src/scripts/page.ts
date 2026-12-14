const theme = document.querySelector<HTMLButtonElement>('.light')!;
theme.hidden = false;
theme.addEventListener('click', () => {
  theme.setAttribute('aria-pressed', String(theme.getAttribute('aria-pressed') !== 'true'));
});

const feedback = document.querySelector<HTMLElement>('.feedback')!;
let timer: number;
for (const button of document.querySelectorAll<HTMLButtonElement>('.answer')) {
  button.disabled = false;
  button.addEventListener('click', async () => {
    const answer = button.textContent!.trim();
    try {
      await navigator.clipboard.writeText(answer);
      feedback.textContent = `Copied ${answer}`;
    } catch {
      window.getSelection()?.selectAllChildren(button);
      feedback.textContent = 'Copy unavailable. Select the answer to copy it manually.';
    }
    window.clearTimeout(timer);
    timer = window.setTimeout(() => { feedback.textContent = ''; }, 3000);
  });
}

const choices = document.querySelector<HTMLElement>('.choices')!;
const buttons = [...choices.querySelectorAll('button')];
const screens = [...document.querySelectorAll<HTMLElement>('.screen')];
function show(index: number) {
  buttons.forEach((button, i) => {
    button.setAttribute('aria-pressed', String(i === index));
    screens[i].hidden = i !== index;
  });
}
buttons.forEach((button, i) => button.addEventListener('click', () => show(i)));
show(0);
choices.hidden = false;
