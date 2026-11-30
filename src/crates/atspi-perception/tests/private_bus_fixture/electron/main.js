// A minimal Electron application for the Computer accessibility tests: one window showing
// ../page.html. Arguments after the application path: --port N (the test's state listener),
// --rows N. Test workload only.
const { app, BrowserWindow } = require('electron');
const path = require('path');

const argv = process.argv.slice(1);
const opt = (name, dflt) => {
  const i = argv.indexOf(name);
  return i >= 0 && argv[i + 1] ? argv[i + 1] : dflt;
};

app.whenReady().then(() => {
  const win = new BrowserWindow({
    width: 640,
    height: 480,
    title: opt('--title', 'electron fixture'),
    webPreferences: { contextIsolation: true, sandbox: false },
  });
  win.loadFile(path.join(__dirname, 'page.html'), {
    query: { port: opt('--port', ''), rows: opt('--rows', '0') },
  });
});
app.on('window-all-closed', () => app.quit());
