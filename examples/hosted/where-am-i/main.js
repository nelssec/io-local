// The position, the speed and the way you face. Press: say something, and the words are shown.
// Nothing is sent or saved. Each part works by itself: one that is switched off says so.
'use strict';

let place = null, placeSays = 'Waiting for a position';
let facing = null, facingSays = 'Waiting for a heading';
let words = 'Press: say something';
let listening = false;

const names = ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW'];

function degrees(value, plus, minus) {
  return `${Math.abs(value).toFixed(5)}\u00b0 ${value < 0 ? minus : plus}`;
}

function draw() {
  iolocal.draw((c) => {
    if (place) {
      c.text(`${degrees(place.latitude, 'N', 'S')}  ${degrees(place.longitude, 'E', 'W')}`, 40, 28, { size: 19, tone: 'peak' });
      c.text(`within ${Math.round(place.accuracy)} m at ${place.time.toTimeString().slice(0, 8)}`, 40, 52, { size: 16 });
      if (place.speed !== null) {
        c.number((place.speed * 3.6).toFixed(0), 40, 74, { height: 48 });
        c.text('km/h', 150, 108, { size: 16 });
      }
    } else {
      iolocal.wrap(placeSays, 440, { size: 19, lines: 2 }).forEach((line, i) => c.text(line, 40, 28 + 24 * i, { size: 19 }));
    }
    if (facing) {
      c.text(`${names[Math.round(facing.degrees / 45) % 8]}  ${Math.round(facing.degrees)}\u00b0`, 270, 90, { size: 22, tone: 'peak' });
      c.text(facing.calibrated ? 'from the compass' : 'from the way you move', 270, 114, { size: 16 });
    } else {
      iolocal.wrap(facingSays, 230, { size: 16, lines: 3 }).forEach((line, i) => c.text(line, 270, 84 + 20 * i, { size: 16 }));
    }
    iolocal.wrap(words, 460, { size: 19, lines: 3 }).forEach((line, i) => c.text(line, 40, 150 + 24 * i, { size: 19, tone: listening ? 'text' : 'peak' }));
  });
}

// on() fails with words to show when the switch in Lens is off.
function follow(name, work, says) {
  try { iolocal.on(name, (got) => { work(got); draw(); }); } catch (error) { says(error.message); }
}

follow('location', (fix) => {
  place = fix.problem ? null : fix;
  placeSays = fix.problem;
}, (text) => { placeSays = text; });

follow('heading', (heading) => {
  facing = heading.problem ? null : heading;
  facingSays = heading.problem;
}, (text) => { facingSays = text; });

iolocal.on('listen', (heard) => {
  listening = !heard.final;
  words = heard.problem || heard.text || 'Nothing was heard';
  draw();
});

iolocal.on('press', () => {
  if (listening) return iolocal.listen.stop();
  try {
    iolocal.listen.start();
    listening = true;
    words = 'Listening';
  } catch (error) { words = error.message; }
  draw();
});

// What was known before is old by now.
iolocal.on('pause', () => { [place, placeSays, facing, facingSays] = [null, 'Waiting for a position', null, 'Waiting for a heading']; });
iolocal.on('resume', draw);
draw();
