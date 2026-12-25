'use strict';
const { test, before, after } = require('node:test');
const assert = require('node:assert');
const net = require('node:net');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const WebSocket = require('ws');

const PORT = 18095;
const FILE = 'a'.repeat(40);
let relay;

before(async () => {
    relay = spawn(process.execPath, [`${__dirname}/relay.js`], { env: { ...process.env, PORT }, stdio: ['ignore', 'pipe', 'inherit'] });
    await once(relay.stdout, 'data');
});
after(() => relay.kill());

function connect(ip, room) {
    const ws = new WebSocket(`ws://127.0.0.1:${PORT}/ws${room ? `?room=${room}` : ''}`, { headers: { 'x-real-ip': ip } });
    ws.got = [];
    ws.on('error', () => {});
    ws.on('message', m => ws.got.push(JSON.parse(m)));
    ws.closed = once(ws, 'close').then(([code]) => code);
    return ws;
}

async function next(ws, type) {
    for (;;) {
        const i = ws.got.findIndex(m => m.t === type);
        if (i >= 0) return ws.got.splice(i, 1)[0];
        await once(ws, 'message');
    }
}

function raw(text) {
    return new Promise((resolve, reject) => {
        const s = net.connect(PORT, '127.0.0.1', () => s.write(text));
        s.on('data', d => { resolve(d.toString()); s.destroy(); });
        s.on('close', () => reject(new Error('no answer')));
        s.on('error', reject);
    });
}

const upload = (room, name, size) =>
    fetch(`http://127.0.0.1:${PORT}/rooms/${room}/files/${name}?format=mp3`, { method: 'PUT', body: Buffer.alloc(size, 7) });

test('a room shares its state and files only with its members', async () => {
    const a = connect('1.1.1.1');
    const { room, state } = await next(a, 'hello');
    assert.equal(state, null);
    a.send(JSON.stringify({ t: 'state', state: { song: 'x' } }));
    a.send(JSON.stringify({ t: 'ping', c: 1 }));
    await next(a, 'pong');
    const b = connect('1.1.1.2', room);
    assert.deepEqual((await next(b, 'hello')).state, { song: 'x' });
    a.send(JSON.stringify({ t: 'state', state: { song: 'y' } }));
    assert.deepEqual((await next(b, 'state')).state, { song: 'y' });
    assert.equal((await upload(room, FILE, 1000)).status, 201);
    assert.equal((await next(b, 'file')).name, FILE);
    const part = await fetch(`http://127.0.0.1:${PORT}/rooms/${room}/files/${FILE}`, { headers: { range: 'bytes=10-19' } });
    assert.equal(part.status, 206);
    assert.equal((await part.arrayBuffer()).byteLength, 10);
    assert.equal((await upload('b'.repeat(22), FILE, 10)).status, 404);
    assert.equal(await connect('1.1.1.3', 'b'.repeat(22)).closed, 4004);
    a.close();
    b.close();
});

test('bad input from a stranger does not end the relay', async () => {
    assert.match(await raw('GET // HTTP/1.1\r\nHost: x\r\n\r\n'), /^HTTP\/1.1 400/);

    const big = connect('2.2.2.1');
    await next(big, 'hello');
    big.send('x'.repeat(200 * 1024));
    await big.closed;

    const broken = connect('2.2.2.2');
    await next(broken, 'hello');
    // a masked text frame that isnt utf 8
    broken._socket.write(Buffer.from([0x81, 0x81, 0, 0, 0, 0, 0xff]));
    await broken.closed;

    const deep = connect('2.2.2.3');
    const { room } = await next(deep, 'hello');
    const other = connect('2.2.2.4', room);
    await next(other, 'hello');
    deep.send('{"t":"state","state":{"a":' + '['.repeat(60000) + ']'.repeat(60000) + '}}');
    await Promise.race([deep.closed, next(other, 'state').catch(() => {})]);

    assert.equal(relay.exitCode, null);
    const fine = connect('2.2.2.5');
    await next(fine, 'hello');
    for (const ws of [deep, other, fine]) ws.close();
});

test('one address and one room get only their share', async () => {
    const first = connect('3.3.3.3');
    const { room } = await next(first, 'hello');
    const all = [first];
    for (let i = 1; i < 20; i++) all.push(connect('3.3.3.3', room));
    await Promise.all(all.slice(1).map(ws => next(ws, 'hello')));
    const second = connect('3.3.3.4');
    const other = (await next(second, 'hello')).room;
    for (let i = 0; i < 19; i++) all.push(connect('3.3.3.3', other));
    await Promise.all(all.slice(20).map(ws => next(ws, 'hello')));
    const last = connect('3.3.3.3');
    all.push(last);
    await next(last, 'hello');
    assert.equal(await connect('3.3.3.3').closed, 1008);

    const size = 64 * 1024 * 1024;
    for (let i = 0; i < 4; i++) assert.equal((await upload(room, String(i).repeat(40), size)).status, 201);
    assert.equal((await upload(room, FILE, size)).status, 503);
    for (const ws of [...all, second]) ws.close();
});
