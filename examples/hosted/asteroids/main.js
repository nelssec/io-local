// Asteroids that pass the Earth in the next days, from NASA's list. Turn: choose. Press: read again.
// It shows how to call an API: a key from a secret field, a query, a list, an error and an empty answer.
//
// The call (api.nasa.gov, "Asteroids - NeoWs"):
//   GET /neo/rest/v1/feed?start_date=2026-12-30&end_date=2027-01-01    at most 7 days
// The key goes in the header X-Api-Key, not in the address. A wrong key gives 403, too many requests 429.
'use strict';

const { settings } = iolocal;
const hour = 3600000;

let list = [];
let chosen = 0;
let says = 'Reading';
let readAt = 0;
let round = 0;

const day = (ahead) => new Date(Date.now() + ahead * 24 * hour).toISOString().slice(0, 10);

async function ask() {
  if (settings.missing.length) throw new Error(`Fill in on your phone, in Lens under Apps: ${settings.missing.join(', ')}`);
  if (!iolocal.fetch) throw new Error('Switch on api.nasa.gov for this app in Lens');
  const url = new URL('https://api.nasa.gov/neo/rest/v1/feed');
  url.searchParams.set('start_date', day(0));
  url.searchParams.set('end_date', day(settings.get('days') - 1));
  const answer = await iolocal.fetch(url, { headers: { 'X-Api-Key': settings.get('key'), Accept: 'application/json' } });
  if (answer.status === 403) throw new Error('NASA does not accept the key. Type it again in Lens');
  if (answer.status === 429) throw new Error('Too many requests with this key. Try again in an hour');
  if (!answer.ok) throw new Error(`NASA answered ${answer.status}`);
  const { near_earth_objects: days } = await answer.json();
  return Object.values(days || {}).flat()
    .map(({ name, close_approach_data: [pass] }) => ({ name: name.replace(/^\((.*)\)$/, '$1'), at: new Date(pass.epoch_date_close_approach), moons: Number(pass.miss_distance.lunar) }))
    .filter((one) => one.at > Date.now() && one.moons <= settings.get('near'))
    .sort((a, b) => a.at - b.at);
}

// Every error is caught here: one in a promise that nobody catches would only leave the old screen.
async function read() {
  const mine = ++round;
  readAt = Date.now();
  if (!list.length) { says = 'Reading'; draw(); }
  try {
    const found = await ask();
    if (mine !== round) return; // a newer request is under way
    list = found;
    says = list.length ? '' : `Nothing passes closer than ${settings.get('near')} distances to the Moon`;
  } catch (error) {
    if (mine !== round) return;
    list = [];
    says = error.message;
  }
  chosen = Math.min(chosen, Math.max(0, list.length - 1));
  draw();
}

const names = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const time = (date) => `${names[date.getDay()]} ${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;

function draw() {
  iolocal.draw((c) => {
    if (says) {
      const lines = iolocal.wrap(says, 440, { size: 19, lines: 4 });
      lines.forEach((line, i) => c.text(line, 270, 90 + 26 * (i - (lines.length - 1) / 2), { size: 19, align: 'center', tone: 'peak' }));
    }
    // Four rows are in view.
    const top = Math.max(0, Math.min(chosen - 1, list.length - 4));
    list.slice(top, top + 4).forEach((one, i) => {
      const y = 28 + 44 * i, on = top + i === chosen, tone = on ? 'peak' : 'text';
      c.text(time(one.at), 62, y, { size: 19, tone });
      c.text(iolocal.wrap(one.name, 190, { size: 19, lines: 1 })[0], 170, y, { size: 19, tone });
      c.text(`${one.moons.toFixed(1)} x Moon`, 478, y, { size: 19, align: 'right', tone });
      if (on) c.brackets(44, y - 19, 452, 38);
    });
    c.text(list.length ? `${chosen + 1} of ${list.length}` : 'Press: read again', 270, 208, { size: 16, align: 'center' });
  });
}

iolocal.on('turn', (steps) => {
  chosen = Math.max(0, Math.min(list.length - 1, chosen + Math.sign(steps)));
  draw();
});
iolocal.on('press', read);
iolocal.on('settings', () => { list = []; read(); });
iolocal.on('resume', () => { if (Date.now() - readAt > hour) read(); });
setInterval(read, hour);
read();
