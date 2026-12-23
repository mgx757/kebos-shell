// Makes docs/protocol/vectors/*.json for protocol v1. Run it only when the
// specification changes: `node scripts/gen-protocol-vectors.mjs`.
//
// This is a second, independent implementation of the encoding in
// docs/protocol/v1.md (Node's own crypto, no Rust), so a Rust test that passes
// these files shows the Rust code follows the specification and not itself.
// ECDSA signatures are random, so running this again changes every signature;
// the files are meant to be checked in and only verified.
import { createHash, createPrivateKey, sign } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const out = join(
  dirname(fileURLToPath(import.meta.url)),
  '..',
  'docs',
  'protocol',
  'vectors',
);
mkdirSync(out, { recursive: true });

const PRE_AUTH_MAX = 4096;
const MAX_FRAME = 1024 * 1024;
const hex = (b) => Buffer.from(b).toString('hex');
const b64 = (b) => Buffer.from(b).toString('base64');
const fill = (n, v) => Buffer.alloc(n, v);

// A fixed test key. It signs nothing outside these files.
const d = Buffer.from(
  '1f1e1d1c1b1a191817161514131211100f0e0d0c0b0a09080706050403020101',
  'hex',
);
const ecdh = (await import('node:crypto')).createECDH('prime256v1');
ecdh.setPrivateKey(d);
const publicKey = ecdh.getPublicKey(); // 65 bytes, 0x04 || X || Y
const key = createPrivateKey({
  key: {
    kty: 'EC',
    crv: 'P-256',
    d: b64url(d),
    x: b64url(publicKey.subarray(1, 33)),
    y: b64url(publicKey.subarray(33)),
  },
  format: 'jwk',
});
function b64url(b) {
  return Buffer.from(b).toString('base64url');
}
// 64 bytes, r then s: what Secure Enclave's rawRepresentation gives.
const signRaw = (message) =>
  sign('sha256', message, { key, dsaEncoding: 'ieee-p1363' });

// ---- frames -------------------------------------------------------------
const frame = (payload) => {
  const body = Buffer.isBuffer(payload)
    ? payload
    : Buffer.from(
        typeof payload === 'string' ? payload : JSON.stringify(payload),
      );
  const head = Buffer.alloc(4);
  head.writeUInt32LE(body.length);
  return Buffer.concat([head, body]);
};
const dev = '00112233445566778899aabbccddeeff';
const sig = b64(fill(64, 7));
const msg = (id, type, rest = {}) => ({ v: 1, id, type, ...rest });
const valid = [
  msg(1, 'hello', { app: 'ishell', appVersion: '1.0.0', protocol: [1] }),
  msg(2, 'challenge', {
    nonce: b64(fill(32, 1)),
    connection: b64(fill(16, 2)),
  }),
  msg(3, 'auth', { deviceId: dev, signature: sig }),
  msg(4, 'ready', {
    deviceId: dev,
    tiers: ['read', 'actions', 'terminal', 'terminalWrite'],
  }),
  msg(5, 'pair', {
    token: 'AbCdEfGhIjKlMnOp-_12',
    publicKey: b64(publicKey),
    deviceName: 'iPhone',
    signature: sig,
  }),
  msg(6, 'pairPending', { code: '042917' }),
  msg(7, 'paired', { deviceId: dev }),
  msg(8, 'snapshot', {
    projects: [
      { id: 'web-api', name: 'Web API', state: 'ready' },
      { id: 'docs', name: 'الوثائق', state: 'starting' },
      { id: 'old', name: 'Old', state: 'stopped' },
    ],
    sessions: [
      { id: 'session-1', name: 'main', shell: 'pwsh', status: 'running' },
    ],
    ports: [{ port: 3000, pid: 4242, process: 'node.exe' }],
    health: { appMemoryMb: 212, cpuPercent: 7, memoryUsedPercent: 61 },
  }),
  msg(9, 'event', {
    event: { kind: 'projectState', projectId: 'web-api', state: 'ready' },
  }),
  msg(10, 'event', {
    event: { kind: 'alert', projectId: null, message: 'Disk almost full' },
  }),
  msg(11, 'event', {
    event: { kind: 'sample', cpuPercent: 12, memoryUsedPercent: 55 },
  }),
  msg(12, 'project.start', {
    projectId: 'web-api',
    counter: 1,
    signature: sig,
  }),
  msg(13, 'project.stop', { projectId: 'web-api', counter: 2, signature: sig }),
  msg(14, 'project.restart', {
    projectId: 'web-api',
    counter: 3,
    signature: sig,
  }),
  msg(15, 'logs.list', { projectId: 'web-api' }),
  msg(16, 'logs', {
    projectId: 'web-api',
    logs: [{ id: 'log-7', startedAt: 1800000000, size: 2048 }],
  }),
  msg(17, 'logs.read', {
    projectId: 'web-api',
    logId: 'log-7',
    offset: 0,
    length: 4096,
    counter: 4,
    signature: sig,
  }),
  msg(18, 'logChunk', {
    projectId: 'web-api',
    logId: 'log-7',
    offset: 0,
    data: b64('hello\r\n'),
    end: true,
  }),
  msg(19, 'output.attach', { sessionId: 'session-1', fromSeq: null }),
  msg(20, 'output.attach', { sessionId: 'session-1', fromSeq: 41 }),
  msg(21, 'output', {
    sessionId: 'session-1',
    seq: 42,
    data: b64('\u001b[32mok\u001b[0m\r\n'),
  }),
  msg(22, 'ack', { sessionId: 'session-1', seq: 42 }),
  msg(23, 'detach', { sessionId: 'session-1' }),
  msg(24, 'input.open', { sessionId: 'session-1', counter: 5, signature: sig }),
  msg(25, 'input.window', { sessionId: 'session-1', seconds: 300 }),
  msg(26, 'input.write', { sessionId: 'session-1', data: b64('ls\r') }),
  msg(27, 'resize', { sessionId: 'session-1', cols: 120, rows: 40 }),
  msg(31, 'session.create', { counter: 6, signature: sig }),
  msg(32, 'session.created', { sessionId: 'session-2' }),
  msg(33, 'session.close', { sessionId: 'session-2' }),
  msg(34, 'ready', { deviceId: dev, tiers: ['read'], approvals: true }),
  msg(35, 'approval', {
    approvalId: '12',
    tab: 'وكيل',
    tool: 'run_command',
    target: 'main',
    folder: 'C:\\code\\web',
    detail: 'npm test -- --run "a b"',
    seconds: 58,
  }),
  msg(36, 'approval', {
    approvalId: '13',
    tab: null,
    tool: 'free_port',
    target: 'Port 3000',
    folder: null,
    detail: 'Stop node.exe (PID 4242)\nStop bun.exe (PID 4243)',
    seconds: 60,
  }),
  msg(37, 'approval.allow', { approvalId: '12', counter: 7, signature: sig }),
  msg(38, 'approval.deny', { approvalId: '13', counter: 8, signature: sig }),
  msg(39, 'approval.closed', { approvalId: '12' }),
  msg(28, 'ping'),
  msg(29, 'pong'),
  msg(30, 'error', {
    code: 'permission_denied',
    message: 'This device may not do that.',
  }),
].map((message) => ({
  name: `${message.type}#${message.id}`,
  message,
  frameHex: hex(frame(message)),
}));

const approval = {
  approvalId: '12',
  tab: null,
  tool: 'run_command',
  target: 'main',
  folder: null,
  detail: 'dir',
  seconds: 60,
};
const raw = (name, payload, outcome, limit = MAX_FRAME, extra = {}) => ({
  name,
  limit,
  frameHex: hex(frame(payload)),
  outcome,
  ...extra,
});
const head = (length) => {
  const h = Buffer.alloc(4);
  h.writeUInt32LE(length);
  return h;
};
const refused = [
  {
    name: 'length of zero',
    limit: PRE_AUTH_MAX,
    frameHex: hex(head(0)),
    outcome: 'size',
  },
  {
    name: 'longer than the limit before authentication',
    limit: PRE_AUTH_MAX,
    frameHex: hex(head(PRE_AUTH_MAX + 1)),
    outcome: 'size',
  },
  {
    name: 'exactly the limit is not refused (waits for the rest)',
    limit: PRE_AUTH_MAX,
    frameHex: hex(head(PRE_AUTH_MAX)),
    outcome: 'incomplete',
  },
  {
    name: 'longer than the largest frame',
    limit: MAX_FRAME,
    frameHex: hex(head(MAX_FRAME + 1)),
    outcome: 'size',
  },
  {
    name: 'only part of the length',
    limit: MAX_FRAME,
    frameHex: '0a00',
    outcome: 'incomplete',
  },
  {
    name: 'length given, data not here yet',
    limit: MAX_FRAME,
    frameHex: hex(Buffer.concat([head(10), Buffer.from('abc')])),
    outcome: 'incomplete',
  },
  raw('not JSON', 'not json', 'invalid'),
  raw('a JSON array', [1], 'invalid'),
  raw('no id', { v: 1, type: 'ping' }, 'invalid'),
  raw('no version', { id: 1, type: 'ping' }, 'invalid'),
  raw('no type', { v: 1, id: 1 }, 'invalid'),
  raw('id that is not a number', { v: 1, id: 'x', type: 'ping' }, 'invalid'),
  raw(
    'another version',
    { v: 2, id: 5, type: 'ping' },
    'unsupportedVersion',
    MAX_FRAME,
    { id: 5 },
  ),
  raw(
    'a type this version does not know',
    { v: 1, id: 6, type: 'future.thing', x: 1 },
    'unknownType',
    MAX_FRAME,
    { id: 6 },
  ),
  raw(
    'a field the type does not have',
    { v: 1, id: 1, type: 'ping', extra: 1 },
    'invalid',
  ),
  raw('a field missing', { v: 1, id: 1, type: 'detach' }, 'invalid'),
  raw(
    'signature of 63 bytes',
    msg(1, 'project.start', {
      projectId: 'web-api',
      counter: 1,
      signature: b64(fill(63, 7)),
    }),
    'invalid',
  ),
  raw(
    'signature that is not base64',
    msg(1, 'project.start', {
      projectId: 'web-api',
      counter: 1,
      signature: '!!!',
    }),
    'invalid',
  ),
  raw(
    'counter of 2^53',
    '{"v":1,"id":1,"type":"project.start","projectId":"web-api","counter":9007199254740992,"signature":"' +
      sig +
      '"}',
    'invalid',
  ),
  raw(
    'a project id with a space',
    msg(1, 'logs.list', { projectId: 'a b' }),
    'invalid',
  ),
  raw(
    'a project id of 65 characters',
    msg(1, 'logs.list', { projectId: 'a'.repeat(65) }),
    'invalid',
  ),
  raw(
    'a control character in a device name',
    msg(1, 'pair', {
      token: 'AbCdEfGhIjKlMnOp-_12',
      publicKey: b64(publicKey),
      deviceName: 'bad\u0007name',
      signature: sig,
    }),
    'invalid',
  ),
  raw(
    'a compressed public key',
    msg(1, 'pair', {
      token: 'AbCdEfGhIjKlMnOp-_12',
      publicKey: b64(publicKey.subarray(0, 33)),
      deviceName: 'iPhone',
      signature: sig,
    }),
    'invalid',
  ),
  raw(
    'a nonce of 31 bytes',
    msg(1, 'challenge', {
      nonce: b64(fill(31, 1)),
      connection: b64(fill(16, 2)),
    }),
    'invalid',
  ),
  raw(
    'a device id in capitals',
    msg(1, 'auth', { deviceId: dev.toUpperCase(), signature: sig }),
    'invalid',
  ),
  raw(
    'input of no bytes',
    msg(1, 'input.write', { sessionId: 'session-1', data: '' }),
    'invalid',
  ),
  raw(
    'a window of 301 seconds',
    msg(1, 'input.window', { sessionId: 'session-1', seconds: 301 }),
    'invalid',
  ),
  raw(
    'a terminal of 0 columns',
    msg(1, 'resize', { sessionId: 'session-1', cols: 0, rows: 40 }),
    'invalid',
  ),
  raw(
    'a CPU load of 101',
    msg(1, 'event', {
      event: { kind: 'sample', cpuPercent: 101, memoryUsedPercent: 5 },
    }),
    'invalid',
  ),
  raw(
    'a state this version does not know',
    msg(1, 'event', {
      event: { kind: 'projectState', projectId: 'a', state: 'failed' },
    }),
    'invalid',
  ),
  raw(
    'an approval whose detail has a control character other than a line end',
    msg(1, 'approval', { ...approval, detail: 'dir\u001b[8m' }),
    'invalid',
  ),
  raw(
    'an approval with a detail of 8,193 characters',
    msg(1, 'approval', { ...approval, detail: 'a'.repeat(8193) }),
    'invalid',
  ),
  raw(
    'an answer to an approval without a signature',
    msg(1, 'approval.deny', { approvalId: '12', counter: 1 }),
    'invalid',
  ),
];
writeFileSync(
  join(out, 'frames.json'),
  JSON.stringify(
    {
      version: 1,
      preAuthMax: PRE_AUTH_MAX,
      maxFrame: MAX_FRAME,
      valid,
      refused,
    },
    null,
    2,
  ) + '\n',
);

// ---- signed bytes -------------------------------------------------------
const certSha256 = createHash('sha256')
  .update('kebos-shell test certificate')
  .digest();
const connection = Buffer.from('a0a1a2a3a4a5a6a7a8a9aaabacadaeaf', 'hex');
const nonce = Buffer.from(
  '000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f',
  'hex',
);
const token = 'AbCdEfGhIjKlMnOp-_12';
const u16 = (n) => {
  const b = Buffer.alloc(2);
  b.writeUInt16BE(n);
  return b;
};
const field = (text) =>
  Buffer.concat([u16(Buffer.byteLength(text)), Buffer.from(text)]);
const u64 = (n) => {
  const b = Buffer.alloc(8);
  b.writeBigUInt64BE(BigInt(n));
  return b;
};
const deviceBytes = Buffer.from(dev, 'hex');

const authBytes = Buffer.concat([
  Buffer.from('KEBOS-V1-AUTH\0'),
  certSha256,
  connection,
  nonce,
  deviceBytes,
]);
const pairBytes = Buffer.concat([
  Buffer.from('KEBOS-V1-PAIR\0'),
  certSha256,
  connection,
  field(token),
  publicKey,
]);
const actionBytes = (counter, code, params) =>
  Buffer.concat([
    Buffer.from('KEBOS-V1-ACTION\0'),
    Buffer.from([1]),
    deviceBytes,
    connection,
    u64(counter),
    Buffer.from([code]),
    ...params.map(field),
  ]);

const actions = [
  ['project.start', 1, 1, ['web-api']],
  ['project.stop', 2, 2, ['web-api']],
  ['project.restart', 3, 3, ['web-api']],
  ['logs.read', 4, 4, ['web-api', 'log-7']],
  ['input.open', 5, 5, ['session-1']],
  ['session.create', 6, 6, []],
  // approvalId, tab, tool, target, folder, detail; '' where there is none.
  [
    'approval.allow',
    7,
    7,
    [
      '12',
      'وكيل',
      'run_command',
      'main',
      'C:\\code\\web',
      'npm test -- --run "a b"',
    ],
  ],
  [
    'approval.deny',
    8,
    8,
    [
      '13',
      '',
      'free_port',
      'Port 3000',
      '',
      'Stop node.exe (PID 4242)\nStop bun.exe (PID 4243)',
    ],
  ],
  ['project.start', 1, 9007199254740991, ['docs']],
];
const vectors = [
  {
    name: 'answer to a challenge',
    kind: 'auth',
    bytesHex: hex(authBytes),
    signatureHex: hex(signRaw(authBytes)),
  },
  {
    name: 'proof of the key while pairing',
    kind: 'pair',
    bytesHex: hex(pairBytes),
    signatureHex: hex(signRaw(pairBytes)),
  },
  ...actions.map(([action, code, counter, parameters]) => {
    const bytes = actionBytes(counter, code, parameters);
    return {
      name: `${action}, counter ${counter}`,
      kind: 'action',
      action,
      counter,
      parameters,
      bytesHex: hex(bytes),
      signatureHex: hex(signRaw(bytes)),
    };
  }),
];
const good = vectors[2];
const flip = (hexText, at) => {
  const b = Buffer.from(hexText, 'hex');
  b[at] ^= 1;
  return hex(b);
};
const invalid = [
  {
    name: 'one bit of the message changed',
    bytesHex: flip(good.bytesHex, good.bytesHex.length / 2 - 1),
    signatureHex: good.signatureHex,
  },
  {
    name: 'one bit of the signature changed',
    bytesHex: good.bytesHex,
    signatureHex: flip(good.signatureHex, 40),
  },
  {
    name: 'a signature for another action',
    bytesHex: vectors[3].bytesHex,
    signatureHex: good.signatureHex,
  },
  {
    name: 'an action signature offered as an answer to a challenge',
    bytesHex: vectors[0].bytesHex,
    signatureHex: good.signatureHex,
  },
  {
    name: 'a signature of 63 bytes',
    bytesHex: good.bytesHex,
    signatureHex: good.signatureHex.slice(0, -2),
  },
  {
    name: 'a signature of 65 bytes',
    bytesHex: good.bytesHex,
    signatureHex: good.signatureHex + '00',
  },
  {
    name: 'a signature of zeros',
    bytesHex: good.bytesHex,
    signatureHex: '00'.repeat(64),
  },
  {
    name: 'the message signed with another connection label',
    bytesHex: hex(actionBytes(1, 1, ['web-api']).fill(0xff, 40, 41)),
    signatureHex: good.signatureHex,
  },
];
writeFileSync(
  join(out, 'signing.json'),
  JSON.stringify(
    {
      version: 1,
      note: 'Signatures are 64 bytes, r then s, over SHA-256 of bytesHex, by the key whose public point is publicKeyHex.',
      publicKeyHex: hex(publicKey),
      deviceId: dev,
      certSha256Hex: hex(certSha256),
      connectionHex: hex(connection),
      nonceHex: hex(nonce),
      token,
      vectors,
      invalid,
    },
    null,
    2,
  ) + '\n',
);
console.log(
  `wrote ${valid.length} frames, ${refused.length} refused, ${vectors.length} signed, ${invalid.length} invalid`,
);
