import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const root = fileURLToPath(new URL('../frontend/', import.meta.url));
const routes = new Map([
  ['/', ['index.html', 'text/html']],
  ['/index.html', ['index.html', 'text/html']],
  ['/style.css', ['style.css', 'text/css']],
  ['/app.js', ['app.js', 'text/javascript']],
]);
const port = 5173;

createServer(async (req, res) => {
  const route = routes.get(new URL(req.url, 'http://127.0.0.1').pathname);
  if (!route || !['GET','HEAD'].includes(req.method ?? '')) {
    res.writeHead(404); res.end('Not found'); return;
  }
  try {
    const data = await readFile(join(root, route[0]));
    res.writeHead(200, {'Content-Type': route[1] + '; charset=utf-8', 'Cache-Control':'no-store'});
    res.end(req.method === 'HEAD' ? undefined : data);
  } catch {
    res.writeHead(500); res.end('Could not read frontend asset');
  }
}).listen(port, '127.0.0.1', () => {
  console.log('HyperTransfer prototype: http://127.0.0.1:' + port);
});
