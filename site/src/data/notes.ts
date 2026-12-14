import type { NoteLine } from '../components/Note.astro';

/**
 * The notes and sums the page shows. Every result is the app's own output: each line was run
 * through `margin_calc::Calculator::evaluate_text` (the `display` field for what the margin shows,
 * the `copy` field for what a click copies). Change a line here only together with its result.
 */

/** The note in docs/screenshots/v0.4 (margin-0.4.0-hero-dark.png), line for line. */
export const porto: NoteLine[] = [
  { h1: 'Weekend in Porto' },
  { task: 'Book flights', done: true },
  { task: 'Reserve hotel near Ribeira' },
  { task: 'Pick a port cellar tour' },
  { h2: 'Budget' },
  { label: 'Flights:', math: '2 * 180 EUR', result: '€360.00' },
  { label: 'Hotel:', math: '3 * 95 EUR', result: '€285.00' },
  { math: 'food = 40 EUR * 3', result: '€120.00' },
  { label: 'Total:', math: 'sum', result: '€765.00' },
  { label: 'in USD:', math: 'prev in USD', result: '$827.73' },
  { h2: 'Quick math' },
  { math: '5 km in miles', result: '3.11 mi' },
  { math: '20% of 1,250', result: '250' },
  { math: '72 F to C', result: '22.22 °C' },
];

/** The same note without the line that needs a currency rate, for the window in the hero. */
export const portoShort: NoteLine[] = porto.filter((line) => !('label' in line && line.label === 'in USD:'));

export const dinner: NoteLine[] = [
  { h1: 'Dinner for six' },
  { task: 'Book the table', done: true },
  { task: 'Order the cake' },
  { h2: 'Shopping' },
  { label: 'Wine:', math: '3 * $14.50', result: '$43.50' },
  { label: 'Cheese:', math: '2 * $8.90', result: '$17.80' },
  { label: 'Bread:', math: '$4.20', result: '$4.20' },
  { label: 'Total:', math: 'sum', result: '$65.50' },
  { label: 'Each:', math: 'prev / 6', result: '$10.92' },
];

export const call: NoteLine[] = [
  { h1: 'Call with Oslo' },
  { math: '90 km/h in mph', result: '55.92 mph' },
  { math: '2 GB in MB', result: '2,000 MB' },
  { math: '72 F to C', result: '22.22 °C' },
  { h2: 'Next year' },
  { math: 'budget = 1.5M', result: '1,500,000' },
  { math: 'budget / 12', result: '125,000' },
  { math: '15% of budget', result: '225,000' },
];

export const move: NoteLine[] = [
  { h1: 'Moving day' },
  { task: 'Book the van', done: true },
  { task: 'Pack the kitchen' },
  { task: 'Plates and bowls', nested: true, done: true },
  { task: 'Glasses', nested: true },
  { task: 'Label the boxes' },
  { task: 'Hand over the keys' },
];

/** The ⌘P browser's rows in docs/screenshots/v0.4 (margin-0.4.0-browser.png). */
export const browser = [
  { title: 'Weekend in Porto', meta: 'Current · 253 characters', current: true },
  { title: 'Tea order', meta: 'Edited 4 minutes ago · 60 characters' },
  { title: 'Groceries', meta: 'Edited 4 minutes ago · 76 characters' },
  { title: 'Reading list', meta: 'Edited 4 minutes ago · 117 characters' },
  { title: 'Kitchen shelf', meta: 'Edited 4 minutes ago · 85 characters' },
  { title: 'Ideas', meta: 'Edited 4 minutes ago · 100 characters' },
];

/** The sums table: what you type, what the margin shows, what a click copies. */
export interface Sum {
  kind: string;
  line: string;
  result: string;
  copy: string;
}

export const sums: [Sum[], Sum[]] = [
  [
    { kind: 'Arithmetic', line: '2 + 3 * 4', result: '14', copy: '14' },
    { kind: 'Percentages', line: '5% of what is 6', result: '120', copy: '120' },
    { kind: 'Units', line: '5 km in miles', result: '3.11 mi', copy: '3.106856 mi' },
    { kind: 'Temperature', line: '72 F to C', result: '22.22 °C', copy: '22.222222 °C' },
    { kind: 'Unit arithmetic', line: '100 km / 2 h', result: '50 km/h', copy: '50 km/h' },
    { kind: 'Area', line: '100 sqm in sq ft', result: '1,076.39 ft²', copy: '1076.391042 ft²' },
    { kind: 'Data', line: '2 GB in MB', result: '2,000 MB', copy: '2000 MB' },
    { kind: 'Words', line: '8 times 9', result: '72', copy: '72' },
  ],
  [
    { kind: 'Variables', line: 'rent = 1200', result: '1,200', copy: '1200' },
    { kind: 'Later lines', line: 'rent * 12', result: '14,400', copy: '14400' },
    { kind: 'Previous result', line: 'prev / 4', result: '3,600', copy: '3600' },
    { kind: 'Scales', line: '5k + 1.5M', result: '1,505,000', copy: '1505000' },
    { kind: 'Functions', line: 'round(3.14159, 2)', result: '3.14', copy: '3.14' },
    { kind: 'Number formats', line: '255 in hex', result: '0xFF', copy: '0xFF' },
    { kind: 'Currencies', line: '$20 + $15', result: '$35.00', copy: '$35.00' },
    { kind: 'Constants', line: 'pi * 2', result: '6.283185', copy: '6.283185' },
  ],
];
