import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';

const [local, windows, seconds = 235] = process.argv.slice(2).map(Number);
assert.ok([local, windows].every(n => Number.isInteger(n) && n > 1023 && n < 65536));
assert.ok(Number.isInteger(seconds) && seconds > 0 && seconds <= 900);
const curl = '/mnt/c/Windows/System32/curl.exe';
createServer((request, response) => {
  const completion = request.method === 'POST' && request.url === '/v1/chat/completions';
  const health = request.method === 'GET' && request.url === '/health';
  if (!completion && !health) return response.writeHead(404).end();
  if (Number(request.headers['content-length']) > 96 * 1024) return response.writeHead(413).end();
  const args = ['--silent', '--max-time', String(seconds), '--write-out', '\n%{http_code}'];
  if (completion) args.push('--header', 'content-type: application/json', '--data-binary', '@-');
  const child = spawn(curl, [...args, `http://127.0.0.1:${windows}${request.url}`], {
    stdio: [completion ? 'pipe' : 'ignore', 'pipe', 'ignore'],
  });
  const chunks = [];
  let bytes = 0;
  child.stdout.on('data', chunk => {
    bytes += chunk.length;
    if (bytes > 512 * 1024) child.kill();
    else chunks.push(chunk);
  });
  child.on('error', () => response.writeHead(502).end());
  child.on('close', code => {
    if (response.destroyed || response.headersSent) return;
    const output = Buffer.concat(chunks).toString('utf8');
    const separator = output.lastIndexOf('\n');
    const status = Number(output.slice(separator + 1));
    if (code || status < 100 || status > 599) return response.writeHead(502).end();
    response.writeHead(status, { 'content-type': 'application/json' }).end(output.slice(0, separator));
  });
  response.on('close', () => {
    if (!response.writableEnded) child.kill();
  });
  if (completion) {
    let inputBytes = 0;
    child.stdin.on('error', () => child.kill());
    request.on('data', chunk => {
      inputBytes += chunk.length;
      if (inputBytes > 96 * 1024) {
        request.unpipe(child.stdin);
        child.kill();
        response.writeHead(413).end();
      }
    });
    request.pipe(child.stdin);
  }
}).listen(local, '127.0.0.1');
