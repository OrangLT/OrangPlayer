// the room code is the only key, clients must check every state field
'use strict';
const http = require('node:http');
const crypto = require('node:crypto');
const { WebSocketServer } = require('ws');

const PORT = Number(process.env.PORT || 8095);
const MAX_MESSAGE = 128 * 1024;
const MAX_ROOMS = 500;
const MAX_MEMBERS = 20;
const MAX_PER_IP = 40;
const MAX_WAITING = 1024 * 1024;
const EMPTY_ROOM_TTL = 5 * 60 * 1000;
const MESSAGES_PER_10S = 60;
const CREATES_PER_MIN = 5;
const ROOM_ID = /^[A-Za-z0-9_-]{22}$/;
const FILE_NAME = /^[0-9a-f]{40}$/;
const MAX_FILE = 64 * 1024 * 1024;
const MAX_FILES_PER_ROOM = 8;
const MAX_FILE_BYTES = 512 * 1024 * 1024;
const MAX_ROOM_BYTES = MAX_FILE_BYTES / 2;
const FILE_TTL = 30 * 60 * 1000;
// the app opens the file as this format, so only names from this list
const FORMATS = new Set(['ogg', 'matroska', 'mp4', 'flac', 'wav', 'mp3', 'aac']);
let fileBytes = 0;

// files stream through, playing starts before the upload ends
const rooms = new Map();
const creates = new Map();
const connected = new Map();

function allow(list, limit, windowMs) {
    const now = Date.now();
    while (list.length && now - list[0] > windowMs) list.shift();
    if (list.length >= limit) return false;
    list.push(now);
    return true;
}

function sendText(ws, text) {
    if (ws.readyState !== ws.OPEN) return;
    // somebody who never reads would fill the memory
    if (ws.bufferedAmount > MAX_WAITING) return ws.terminate();
    ws.send(text);
}

function parseUrl(text) {
    try {
        return new URL(text, 'http://relay');
    } catch {
        return null;
    }
}

const send = (ws, msg) => sendText(ws, JSON.stringify(msg));
const members = room => ({ t: 'members', n: room.members.size });

function dropFile(room, name) {
    const f = room.files.get(name);
    if (!f) return;
    room.files.delete(name);
    f.dropped = true;
    for (const res of f.waiting) res.destroy();
    freeFile(f);
}

// a slow download keeps a dropped file in memory, so it still counts
function freeFile(f) {
    if (!f.dropped || f.freed || f.readers.size) return;
    f.freed = true;
    fileBytes -= f.size;
}

const roomBytes = room => [...room.files.values()].reduce((sum, f) => sum + f.size, 0);

function dropRoom(id) {
    const room = rooms.get(id);
    for (const name of [...room.files.keys()]) dropFile(room, name);
    rooms.delete(id);
}

function reply(res, status, text) {
    res.writeHead(status, { 'Content-Type': 'text/plain', 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff' });
    res.end(text + '\n');
}

function joinPage(res, id) {
    const app = `orangplayer://join/${id}`;
    res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Cache-Control': 'no-store',
        'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        'Referrer-Policy': 'no-referrer',
        'X-Content-Type-Options': 'nosniff',
    });
    res.end(`<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<meta http-equiv="refresh" content="0;url=${app}"><title>Listen together, OrangPlayer</title>
<style>body{font:16px system-ui,sans-serif;background:#111;color:#eee;display:grid;place-items:center;min-height:90vh;margin:0}
main{text-align:center;max-width:28em;padding:1em}a.b{display:inline-block;margin:1em 0;padding:.7em 1.4em;border-radius:8px;background:#f58220;color:#111;text-decoration:none;font-weight:600}
p{color:#aaa}</style><main><h1>Listen together</h1><a class="b" href="${app}">Open OrangPlayer</a>
<p>Nothing happened? Install OrangPlayer 1.2.2 or newer, or paste this code in Settings, Listen together:</p><p><code>${id}</code></p></main>`);
}

const server = http.createServer((req, res) => {
    const url = parseUrl(req.url);
    if (!url) return reply(res, 400, 'bad address');
    const parts = url.pathname.split('/').filter(Boolean);
    if (req.method === 'GET' && parts.length === 2 && parts[0] === 'join' && ROOM_ID.test(parts[1])) return joinPage(res, parts[1]);
    if (parts.length !== 4 || parts[0] !== 'rooms' || parts[2] !== 'files' || !ROOM_ID.test(parts[1]) || !FILE_NAME.test(parts[3]))
        return reply(res, 404, 'OrangPlayer listen together relay');
    const room = rooms.get(parts[1]);
    if (!room || !room.members.size) return reply(res, 404, 'no such room');
    const name = parts[3];
    const headers = { 'Content-Type': 'application/octet-stream', 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff',
                      'Content-Disposition': 'attachment' };
    if (req.method === 'GET') {
        const f = room.files.get(name);
        if (!f) return reply(res, 404, 'no such file');
        f.readers.add(res);
        res.on('close', () => {
            f.readers.delete(res);
            f.waiting.delete(res);
            freeFile(f);
        });
        // ranges only once finished, so seeking ahead doesnt wait for the start
        const range = f.done && /^bytes=(\d+)-(\d*)$/.exec(req.headers.range || '');
        if (range) {
            const start = Number(range[1]), end = Math.min(range[2] ? Number(range[2]) : f.size - 1, f.size - 1);
            if (start > end) return reply(res, 416, 'range');
            res.writeHead(206, { ...headers, 'Content-Length': end - start + 1, 'Content-Range': `bytes ${start}-${end}/${f.size}` });
            return res.end(f.data.subarray(start, end + 1));
        }
        res.writeHead(200, { ...headers, 'Content-Length': f.size, ...(f.done ? { 'Accept-Ranges': 'bytes' } : {}) });
        for (const c of f.chunks) res.write(c);
        if (f.done) return res.end();
        f.waiting.add(res);
        return;
    }
    if (req.method !== 'PUT') return reply(res, 405, 'method');
    if (room.files.has(name)) return reply(res, 200, 'have it');
    const format = url.searchParams.get('format');
    if (!FORMATS.has(format)) return reply(res, 400, 'format');
    const size = Number(req.headers['content-length']);
    if (!(Number.isInteger(size) && size > 0 && size <= MAX_FILE)) return reply(res, 413, 'too big');
    if (room.files.size >= MAX_FILES_PER_ROOM || roomBytes(room) + size > MAX_ROOM_BYTES || fileBytes + size > MAX_FILE_BYTES) return reply(res, 503, 'full');
    fileBytes += size;
    const f = { chunks: [], got: 0, size, format, done: false, waiting: new Set(), readers: new Set(), added: Date.now() };
    room.files.set(name, f);
    for (const m of room.members) send(m, { t: 'file', name, format });
    const fail = (status, text) => {
        if (f.done || room.files.get(name) !== f) return;
        dropFile(room, name);
        reply(res, status, text);
        req.destroy();
    };
    req.on('data', c => {
        f.got += c.length;
        if (f.got > size) return fail(413, 'too big');
        f.chunks.push(c);
        for (const l of f.waiting) l.write(c);
    });
    req.on('error', () => fail(400, 'broken upload'));
    req.on('aborted', () => fail(400, 'broken upload'));
    req.on('end', () => {
        if (f.got !== size || room.files.get(name) !== f) return fail(400, 'broken upload');
        f.done = true;
        f.data = Buffer.concat(f.chunks);
        f.chunks = [f.data];
        for (const l of f.waiting) l.end();
        f.waiting.clear();
        reply(res, 201, 'ok');
    });
});
const wss = new WebSocketServer({ server, path: '/ws', maxPayload: MAX_MESSAGE, perMessageDeflate: false });

wss.on('connection', (ws, req) => {
    // ws closes the connection by itself, without this one bad frame ends the relay
    ws.on('error', () => {});
    // nginx sets this from cloudflare, the relay only listens on loopback
    const ip = req.headers['x-real-ip'] || req.socket.remoteAddress;
    const count = connected.get(ip) || 0;
    if (count >= MAX_PER_IP) return ws.close(1008, 'too many');
    connected.set(ip, count + 1);
    ws.on('close', () => {
        const left = connected.get(ip) - 1;
        if (left) connected.set(ip, left);
        else connected.delete(ip);
    });
    const asked = parseUrl(req.url)?.searchParams.get('room');
    let id = asked;
    if (!asked) {
        if (!creates.has(ip)) creates.set(ip, []);
        if (!allow(creates.get(ip), CREATES_PER_MIN, 60 * 1000)) return ws.close(1008, 'slow down');
        if (rooms.size >= MAX_ROOMS) return ws.close(1013, 'full');
        id = crypto.randomBytes(16).toString('base64url');
        rooms.set(id, { state: 'null', members: new Set(), emptySince: 0, files: new Map() });
    }
    const room = ROOM_ID.test(id) && rooms.get(id);
    if (!room) return ws.close(4004, 'no such room');
    if (room.members.size >= MAX_MEMBERS) return ws.close(1013, 'room full');

    room.members.add(ws);
    room.emptySince = 0;
    ws.alive = true;
    const budget = [];
    sendText(ws, `{"t":"hello","room":"${id}","state":${room.state},"s":${Date.now()}}`);
    for (const m of room.members) send(m, members(room));

    ws.on('pong', () => (ws.alive = true));
    ws.on('message', (data, binary) => {
        if (binary || !allow(budget, MESSAGES_PER_10S, 10 * 1000)) return ws.close(1008, 'slow down');
        let msg;
        try {
            msg = JSON.parse(data.toString('utf8'));
        } catch {
            return ws.close(1007, 'bad message');
        }
        if (!msg || typeof msg !== 'object') return ws.close(1007, 'bad message');
        if (msg.t === 'ping' && typeof msg.c === 'number') return send(ws, { t: 'pong', c: msg.c, s: Date.now() });
        if (msg.t === 'need' && typeof msg.name === 'string' && FILE_NAME.test(msg.name)) {
            if (room.files.has(msg.name)) return send(ws, { t: 'file', name: msg.name, format: room.files.get(msg.name).format });
            for (const m of room.members) if (m !== ws) send(m, { t: 'need', name: msg.name });
            return;
        }
        if (msg.t !== 'state' || !msg.state || typeof msg.state !== 'object' || Array.isArray(msg.state))
            return ws.close(1007, 'bad message');
        try {
            room.state = JSON.stringify(msg.state);
        } catch {
            // too many levels
            return ws.close(1007, 'bad message');
        }
        for (const m of room.members) if (m !== ws) sendText(m, `{"t":"state","state":${room.state}}`);
    });
    ws.on('close', () => {
        room.members.delete(ws);
        if (!room.members.size) room.emptySince = Date.now();
        for (const m of room.members) send(m, members(room));
    });
});

setInterval(() => {
    for (const ws of wss.clients) {
        if (!ws.alive) ws.terminate();
        ws.alive = false;
        ws.ping();
    }
    const now = Date.now();
    for (const [id, room] of rooms) {
        if (room.emptySince && now - room.emptySince > EMPTY_ROOM_TTL) {
            dropRoom(id);
            continue;
        }
        for (const [name, f] of room.files) if (f.done && now - f.added > FILE_TTL) dropFile(room, name);
    }
    for (const [ip, list] of creates) if (!list.length || now - list[list.length - 1] > 60 * 1000) creates.delete(ip);
}, 30 * 1000).unref();

server.headersTimeout = 10 * 1000;
server.listen(PORT, '127.0.0.1', () => console.log(`relay on 127.0.0.1:${PORT}`));
