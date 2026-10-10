// Sequential-message soak: N Browser.getVersion round trips over ONE connection.
// Control for the recursive message_loop (stack overflow after ~35 messages on a82bef8 debug).
import { WebSocket } from 'ws';
const WS = process.env.WS || 'ws://127.0.0.1:9222';
const N = Number(process.env.N || 600);
const ws = new WebSocket(WS);
let answered = 0, next = 1;
const done = (why) => { console.log(JSON.stringify({ n: N, answered, why })); process.exit(answered === N ? 0 : 1); };
const to = setTimeout(() => done('timeout'), 20000);
ws.on('open', () => ws.send(JSON.stringify({ id: next++, method: 'Browser.getVersion' })));
ws.on('message', () => { answered++; if (answered === N) { clearTimeout(to); done('ok'); } else ws.send(JSON.stringify({ id: next++, method: 'Browser.getVersion' })); });
ws.on('close', () => done('connection closed by server'));
ws.on('error', () => done('socket error'));
