// Runs before the first paint (a plain script in <head>, after the stylesheets).
// m-enter: the hero's words wait for motion.js instead of flashing; m-enter-done shows them if it is late.
// mo-js: the pinned-chapters moment may hide what it will reveal; mo-safe shows everything if it never runs.
document.documentElement.classList.add('m-enter', 'mo-js');
setTimeout(() => document.documentElement.classList.add('m-enter-done'), 700);
setTimeout(() => document.documentElement.classList.add('mo-safe'), 2500);
