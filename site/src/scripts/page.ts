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

// Reveal the existing text visually. The accessible text and line widths stay fixed.
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const replay = document.querySelector<HTMLButtonElement>('.replay')!;
const calculations = document.querySelector<HTMLElement>('.calculations')!;
const animations: Animation[] = [];

function stopDemo() {
  for (const animation of animations) animation.cancel();
  animations.length = 0;
}

function demonstrate(delay: number) {
  stopDemo();
  for (const row of calculations.querySelectorAll('.calculation:not(:first-child)')) {
    const text = row.querySelector('.formula')!;
    const caret = row.querySelector('.caret')!;
    const result = row.querySelector('.answer')!;
    const duration = text.textContent!.length * 82;

    // Measure glyph boundaries so a step never cuts a proportional letter in half.
    const range = document.createRange();
    range.selectNodeContents(text);
    const width = range.getBoundingClientRect().width;
    const stops = Array.from({ length: text.textContent!.length + 1 }, (_, index) => {
      range.setEnd(text.firstChild!, index);
      return index ? 100 * range.getBoundingClientRect().width / width : 0;
    });
    animations.push(
      text.animate(stops.map(x => ({
        clipPath: `inset(-2px ${100 - x}% -2px 0)`, easing: 'step-end',
      })), { delay, duration, fill: 'backwards' }),
      caret.animate(stops.map(x => ({
        transform: `translateX(${x}%)`, opacity: 1, easing: 'step-end',
      })), { delay, duration }),
      result.animate([
        { opacity: 0, transform: 'translateX(-6px)' },
        { opacity: 1, transform: 'none' },
      ], { delay: delay + duration, duration: 260, easing: 'ease-out', fill: 'backwards' }),
    );
    delay += duration + 440;
  }
}

replay.hidden = reduced.matches;
replay.addEventListener('click', () => demonstrate(100));
calculations.addEventListener('focusin', stopDemo);
calculations.addEventListener('pointerdown', stopDemo);
reduced.addEventListener('change', () => {
  stopDemo();
  replay.hidden = reduced.matches;
});
if (!reduced.matches) demonstrate(850);
calculations.classList.add('ready');

// Native anchors handle focus, deep links and history. Only the highlight follows scroll.
const header = document.querySelector<HTMLElement>('.tour-header')!;
const links = [...header.querySelectorAll('a')];
const screens = [...document.querySelectorAll<HTMLElement>('.screen')];
let current = -1;
let scheduled = false;
function highlight() {
  scheduled = false;
  const top = header.offsetHeight;
  const line = top + Math.min(innerHeight - top, screens[0].offsetHeight) / 2;
  const index = screens.findLastIndex(screen => screen.getBoundingClientRect().top <= line);
  const next = Math.max(0, index);
  if (next === current) return;
  links[current]?.removeAttribute('aria-current');
  links[next].setAttribute('aria-current', 'location');
  header.style.setProperty('--progress', String((next + 1) / screens.length));
  current = next;
}
function scheduleHighlight() {
  if (scheduled) return;
  scheduled = true;
  requestAnimationFrame(highlight);
}
addEventListener('scroll', scheduleHighlight, { passive: true });
addEventListener('resize', scheduleHighlight);
highlight();

// The sample contains the Markdown inputs only. Margin supplies the results.
const sample = document.querySelector<HTMLElement>('.sample')!;
const note = sample.querySelector('textarea')!;
const copyStatus = sample.querySelector('[role=status]')!;
const copyNote = sample.querySelector('button')!;
copyNote.hidden = false;
copyNote.addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(note.value);
    copyStatus.textContent = 'Copied. Paste into a new note.';
    note.hidden = true;
  } catch {
    copyStatus.textContent = 'Select and copy the Markdown below.';
    note.hidden = false;
    note.focus();
    note.select();
  }
});
