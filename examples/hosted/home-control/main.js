// Home Assistant on the glasses. Turn: choose. Press: switch it, or open a folder. All of it is set
// up on the phone (Glasses, Apps, Set up): the addresses, the token, which devices, and the folders.
//
// The calls are those of Home Assistant's REST API (developers.home-assistant.io/docs/api/rest):
//   GET  /api/                              whether it is there
//   GET  /api/states/<entity_id>            one entity, or 404
//   GET  /api/states                        all of them
//   POST /api/template                      a small text made there; needs an administrator's token
//   POST /api/services/<domain>/<service>   with { "entity_id": ... }
// each with "Authorization: Bearer <token>". A token that is not accepted gives 401.
'use strict';

const { settings } = iolocal;

// What a press does, by the first part of the entity's name. Everything else is only shown: locks
// and alarms ask for more care than one press.
const actions = {
  light: 'toggle', switch: 'toggle', fan: 'toggle', input_boolean: 'toggle', media_player: 'toggle', climate: 'toggle',
  scene: 'turn_on', script: 'turn_on',
};
// The kinds offered on the phone, each with its group there and Lens's icon. The manifest names two
// of the groups, for the one thermostat and the one alarm.
const groups = {
  light: ['Lights', 'light'], switch: ['Switches', 'plug'], input_boolean: ['Switches', 'switch'], fan: ['Fans', 'fan'], climate: ['Climate', 'thermometer'], alarm_control_panel: ['Alarms', 'shield'],
  media_player: ['Players', 'speaker'], scene: ['Scenes', 'scene'], script: ['Scenes', 'script'], cover: ['Covers', 'blinds'], lock: ['Locks', 'lock'], person: ['People', 'person'],
  weather: ['Sensors', 'cloud'], sensor: ['Sensors', 'sensor'], binary_sensor: ['Sensors', 'motion'],
};
const kinds = Object.keys(groups);
const kind = (id) => id.split('.')[0];
const isID = (id) => /^[a-z0-9_]+\.[a-z0-9_]+$/.test(id);

// ---- Home Assistant, at home or over Tailscale ----------------------------------------------

let route = 0; // the address that answered last

const routes = () => [['At home', settings.get('home')], ['Over Tailscale', settings.get('away')]].filter(([, address]) => address);

const askAt = (address, path, body) => iolocal.fetch(address + path, {
  method: body ? 'POST' : 'GET',
  headers: { Authorization: `Bearer ${settings.get('token')}`, 'Content-Type': 'application/json' },
  body: body && JSON.stringify(body),
});
const why = (error) => error.message.replace(/^(The request failed|Refused): /, '');

// Reading is tried at one address and then at the other. An order is not (`once`): one that got no
// answer may have been carried out all the same.
async function ask(path, body, once) {
  const all = routes(), failed = [];
  if (!iolocal.fetch) throw new Error(`Switch on ${all[0][1]} for this app in Lens`);
  for (let turn = 0; turn < (once ? 1 : all.length); turn += 1) {
    const at = (route + turn) % all.length;
    try {
      const answer = await askAt(all[at][1], path, body);
      route = at;
      tellPhone(all.length > 1 ? `Two routes, ${at === 0 ? 'at home' : 'Tailscale'} now` : 'Connected', 'ok');
      return answer;
    } catch (error) { failed.push(why(error)); }
  }
  tellPhone('Does not answer', 'warn');
  throw new Error(failed.join('. '));
}

let told = '';
function tellPhone(text, tone) {
  if (text === told) return;
  told = text;
  try { settings.status('server', { text, tone }); } catch (error) { console.log(error.message); }
}

const refused = 'Home Assistant does not accept the token';

// ---- What the form on the phone asks for ----------------------------------------------------

function ready() {
  if (settings.missing.length) throw new Error(`Still to fill in: ${settings.missing.join(', ')}`);
  if (!iolocal.fetch) throw new Error('Saved. Now switch the address on for this app in Lens, then try again');
}

iolocal.on('action', async () => {
  ready();
  const said = [];
  let good = 0;
  for (const [name, address] of routes()) {
    try {
      const { ok, status } = await askAt(address, '/api/');
      said.push(`${name}: ${status === 401 ? 'the token is not accepted' : ok ? 'answers' : `error ${status}`}`);
      if (ok) good += 1;
    } catch (error) { said.push(`${name}: ${why(error)}`); }
  }
  if (!good) throw new Error(said.join('. '));
  return said.join('. ');
});

// Names and rooms in one short text. All states at once can be more than an app may be sent.
const template = `{% set ns = namespace(all=[]) %}{% for s in states if s.domain in ${JSON.stringify(kinds)} %}`
  + '{% set ns.all = ns.all + [[s.entity_id, s.name, area_name(s.entity_id) or ""]] %}{% endfor %}{{ ns.all | to_json }}';

async function entities() {
  const short = await ask('/api/template', { template });
  if (short.ok) return short.json();
  // A token of somebody who is not an administrator may not do that.
  const all = await ask('/api/states');
  if (all.status === 401) throw new Error(refused);
  if (!all.ok) throw new Error(`Home Assistant answered ${all.status}`);
  return (await all.json()).map((entity) => [entity.entity_id, entity.attributes?.friendly_name || entity.entity_id, '']);
}

iolocal.on('offer', async () => {
  ready();
  const found = (await entities()).filter(([id]) => isID(id) && kinds.includes(kind(id)));
  // If there is no place for all, the kinds that come first above go first.
  const some = found.sort((a, b) => kinds.indexOf(kind(a[0])) - kinds.indexOf(kind(b[0])) || a[1].localeCompare(b[1])).slice(0, 300);
  // One list for all four fields: the manifest says that the others share it.
  settings.offer('shown', some.map(([id, name, area]) => ({ value: id, label: name, detail: area ? `${id} \u00b7 ${area}` : id, group: groups[kind(id)][0], icon: groups[kind(id)][1] })));
  return found.length > some.length ? `${some.length} of ${found.length} devices` : `${some.length} devices`;
});

// ---- On the glasses -------------------------------------------------------------------------

const known = new Map(); // id -> { id, name, state }
let rows = []; // what stands on the display: a device, { folder, at }, or { back: true }
let inside = null; // the folder that is open, by its place
let chosen = 0;
let problem = '';
let failed = false; // an order did not go through: that stays to be read until the next press
let note = '';
let busy = false;
let timer = 0;
let round = 0;

const nameOf = (row) => (row.back ? 'Back' : row.folder ? row.folder.name : row.name);
const device = (id) => {
  if (!known.has(id)) known.set(id, { id, name: id, state: '...' });
  return known.get(id);
};

// Which rows there are; `keep` is the id or the folder's name to stay on.
function lay(keep) {
  const one = ['climate', 'alarm'].map((key) => settings.get(key)).filter(Boolean);
  const shown = [...new Set([...settings.get('shown'), ...one])].filter(isID), byFolder = settings.get('layout') === 'folders';
  const folders = settings.get('folders').map((folder) => ({ ...folder, items: folder.items.filter(isID) }));
  const inFolders = folders.flatMap((folder) => folder.items);
  if (!byFolder || !folders[inside]) inside = null;
  if (!byFolder) rows = [...new Set([...shown, ...inFolders])].map(device);
  else if (inside !== null) rows = [{ back: true }, ...folders[inside].items.map(device)];
  else rows = [...folders.map((folder, at) => ({ folder, at })), ...shown.filter((id) => !inFolders.includes(id)).map(device)];
  const at = rows.findIndex((row) => (row.id || nameOf(row)) === keep);
  chosen = at >= 0 ? at : Math.min(chosen, Math.max(0, rows.length - 1));
}

function setUp() {
  round += 1;
  told = '';
  failed = false;
  const { missing } = settings, row = rows[chosen];
  lay(row && (row.id || nameOf(row)));
  problem = missing.length ? `Fill in on your phone, in Lens under Apps: ${missing.join(', ')}`
    : !iolocal.fetch ? `Switch on ${settings.get('home')} for this app in Lens`
      : !rows.length ? 'Choose your devices on your phone, in Lens under Apps' : '';
  clearInterval(timer);
  if (!problem) timer = setInterval(read, (settings.get('every') || 15) * 1000);
  draw();
}

function take(entity) {
  const { friendly_name: name, unit_of_measurement: unit, current_temperature: warm } = entity.attributes || {};
  const one = device(entity.entity_id);
  one.name = String(name || one.id);
  one.state = String(entity.state).replaceAll('_', ' ') + (unit ? ` ${unit}` : '') + (warm === undefined || warm === null ? '' : `, ${warm}\u00b0`);
}

// Only what is on the list that is open, one after the other.
async function read() {
  if (busy || settings.missing.length || !iolocal.fetch || !rows.length) return;
  busy = true;
  const mine = round;
  try {
    for (const { id } of rows.filter((row) => row.id)) {
      const answer = await ask(`/api/states/${id}`);
      if (mine !== round) break;
      if (answer.status === 401) throw new Error(`${refused}. Type it again in Lens`);
      if (answer.ok) take(await answer.json());
      else device(id).state = answer.status === 404 ? 'not found' : `error ${answer.status}`;
    }
    if (mine === round && !failed) problem = '';
  } catch (error) {
    if (mine === round && !failed) problem = error.message;
  }
  busy = false;
  draw();
  if (mine !== round) read();
}

async function press() {
  note = '';
  if (problem) { failed = false; return read(); }
  const row = rows[chosen];
  if (!row) return;
  if (!row.id) {
    const from = inside;
    inside = row.back ? null : row.at;
    round += 1;
    lay();
    chosen = row.back ? from : Math.min(1, rows.length - 1);
    draw();
    return read();
  }
  const action = actions[kind(row.id)];
  if (!action) { note = 'This one is only shown'; return draw(); }
  note = `${row.name}: asked`;
  draw();
  try {
    const answer = await ask(`/api/services/${kind(row.id)}/${action}`, { entity_id: row.id }, true);
    if (!answer.ok) throw new Error(`Home Assistant answered ${answer.status}`);
    note = '';
    // The states that changed come back with the answer.
    for (const entity of await answer.json()) if (known.has(entity.entity_id)) take(entity);
    // Some devices take a moment to say what became of it.
    setTimeout(read, 1000);
  } catch (error) { note = ''; problem = error.message; failed = true; }
  draw();
}

const cut = (text, width, size) => iolocal.wrap(text, width, { size, lines: 1 })[0] || '';

function list(c) {
  const top = Math.max(0, Math.min(chosen - 1, rows.length - 4));
  rows.slice(top, top + 4).forEach((row, i) => {
    const y = 28 + 44 * i, on = top + i === chosen, tone = on ? 'peak' : 'text';
    const state = cut(row.back ? '' : row.folder ? `${row.folder.items.length} >` : row.state, 170, 19);
    c.text(cut(row.back ? '< Back' : nameOf(row), 400 - iolocal.measure(state, 19), 19), 62, y, { size: 19, tone });
    c.text(state, 478, y, { size: 19, align: 'right', tone });
    if (on) c.brackets(44, y - 19, 452, 38);
  });
}

function tiles(c) {
  const top = Math.floor(chosen / 4) * 4;
  rows.slice(top, top + 4).forEach((row, i) => {
    const x = 44 + 232 * (i % 2), y = 8 + 92 * Math.floor(i / 2), on = top + i === chosen, tone = on ? 'peak' : 'text';
    c.rect(x, y, 220, 84, { radius: 10, width: on ? 4 : 2, tone: on ? 'peak' : 'quiet' });
    c.text(cut(row.name, 192, 19), x + 14, y + 28, { size: 19, tone });
    c.text(cut(row.state, 192, 16), x + 14, y + 58, { size: 16, tone });
  });
}

function draw() {
  iolocal.draw((c) => {
    if (problem || !rows.length) {
      const lines = iolocal.wrap(problem, 440, { size: 19, lines: 5 });
      lines.forEach((line, i) => c.text(line, 270, 96 + 26 * (i - (lines.length - 1) / 2), { size: 19, align: 'center', tone: 'peak' }));
      c.text('Press: try again', 270, 204, { size: 16, align: 'center' });
      return;
    }
    if (settings.get('layout') === 'tiles') tiles(c); else list(c);
    c.text(note || `${chosen + 1} of ${rows.length}`, 270, 208, { size: 16, align: 'center' });
  });
}

iolocal.on('turn', (steps) => {
  if (!rows.length) return;
  chosen = Math.max(0, Math.min(rows.length - 1, chosen + Math.sign(steps)));
  note = '';
  draw();
});
iolocal.on('press', press);
// Back on the display it may be another network: begin with the address at home again.
iolocal.on('resume', () => { route = 0; read(); });
iolocal.on('settings', () => { route = 0; setUp(); read(); });
// Only the place in the list is saved, and only when the app is left: never the token.
const keep = () => { if (rows[chosen]) iolocal.storage.set('chosen', rows[chosen].id || nameOf(rows[chosen])).catch((error) => console.log(error.message)); };
iolocal.on('pause', keep);
iolocal.on('stop', keep);

(async () => {
  setUp();
  const last = await iolocal.storage.get('chosen').catch(() => null);
  if (last !== null) { lay(last); draw(); }
  read();
})();
