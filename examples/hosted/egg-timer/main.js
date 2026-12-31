// An egg timer that rings after it was closed. Turn: more or fewer minutes. Press: start, or stop.
// The app does not run while it is closed: it leaves one notice with Lens, which shows it when it is time.
'use strict';

let minutes = 6, until = null;

function draw() {
  const left = until === null ? 0 : until - Date.now(), going = left > 0;
  const text = going ? `Ready in ${Math.ceil(left / 60000)} min. You can close this.` : 'Turn: minutes, press: start';
  iolocal.draw((c) => {
    c.text('Egg timer', 270, 24, { size: 19, align: 'center' });
    c.number(String(going ? Math.ceil(left / 60000) : minutes), 270, 60, { height: 72, align: 'center' });
    c.text(iolocal.notice ? text : 'Allow notices for this app in Lens', 270, 180, { size: 16, align: 'center' });
  });
}

iolocal.on('turn', (steps) => {
  if (until !== null && until > Date.now()) return;
  minutes = Math.min(60, Math.max(1, minutes + steps));
  draw();
});

iolocal.on('press', () => {
  if (!iolocal.notice) return;
  if (until !== null && until > Date.now()) {
    until = null;
    iolocal.notice.cancel();
  } else {
    until = Date.now() + minutes * 60000;
    iolocal.notice.at(until, 'Your eggs are ready');
  }
  iolocal.storage.set('until', until);
  draw();
});

iolocal.on('resume', draw);
setInterval(draw, 20000);
iolocal.storage.get('until').then((kept) => { until = kept; draw(); });
