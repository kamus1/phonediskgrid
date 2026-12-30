import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';

const html = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
const core = /<script id="core">([\s\S]*?)<\/script>/.exec(html)[1];
const { buildFromReport, buildFromUsb, classify, newContext } = new Function(core + ';return {buildFromReport, buildFromUsb, classify, newContext}')();

const U1 = 'AAAAAAAA-1111-2222-3333-444444444444', U2 = 'BBBBBBBB-1111-2222-3333-444444444444', U3 = 'CCCCCCCC-1111-2222-3333-444444444444';
const row = (col, path, size) => [size, ...Array(col - 2).fill('0'), path, 'extra'].join('\t');
const MB = 1e6, V = '/private/var/';
const data = [
  [V + 'mobile/Media/DCIM/100APPLE/IMG_1.HEIC', 3 * MB], [V + 'mobile/Media/DCIM/100APPLE/IMG_1.MOV', 2 * MB],
  [V + 'mobile/Media/DCIM/100APPLE/IMG_2.MOV', 900 * MB],
  [V + `containers/Bundle/Application/${U1}/WhatsApp.app/WhatsApp`, 200 * MB],
  [V + `mobile/Containers/Data/Application/${U2}/Library/SplashBoard/Snapshots/sceneID:net.whatsapp.WhatsApp-default/a.ktx`, 1 * MB],
  [V + `mobile/Containers/Shared/AppGroup/${U3}/Library/Preferences/group.net.whatsapp.WhatsApp.shared.plist`, 100],
  [V + `mobile/Containers/Shared/AppGroup/${U3}/Message/Media/v.mp4`, 500 * MB],
  [V + 'mobile/Library/Caches/com.apple.cache_delete/com.apple.X.discardedCaches/77/com.google.photos.mdd.downloads/f', 700 * MB],
  ['/System/Library/some', 50 * MB],
];
const sum = data.reduce((t, d) => t + d[1], 0);
const listing = col => `Volume:\t/private/var/mobile\nUsed:\t${sum + 1000 * MB}\nsize\tother\n` + data.map(d => row(col, ...d)).join('\n') + '\n';
function tar(files) {
  const b = [];
  for (const [n, t] of files) {
    const c = Buffer.from(t), h = Buffer.alloc(512);
    h.write(n, 0); h.write(c.length.toString(8).padStart(11, '0'), 124); h.write('0', 156); h.write('ustar', 257);
    b.push(h, c, Buffer.alloc((512 - c.length % 512) % 512));
  }
  return Buffer.concat([...b, Buffer.alloc(1024)]);
}
async function* chunks(b, n = 777) { for (let i = 0; i < b.length; i += n) yield new Uint8Array(b.subarray(i, i + n)); }
const open = (name, b, apps) => buildFromReport([{ name, it: chunks(b) }], apps);
const find = (n, ...r) => r.reduce((x, k) => x?.c?.find(h => h.n === k), n);

for (const [ios, col] of [['18', 9], ['27', 13]]) test(`reads the compressed report, path in column ${col} (iOS ${ios})`, async () => {
  const r = await open('FilesystemMeta.tar.gz', gzipSync(tar([['x/README.txt', 'hello'], ['x/private_var_mobile-1.fslisting', listing(col)]])));
  assert.equal(r.seen, sum);
  assert.equal(r.rows, data.length);
  assert.equal(find(r.root, 'Photos and videos', 'Videos').s, 900 * MB);
  assert.equal(find(r.root, 'Photos and videos', 'Live Photos (video part)').s, 2 * MB);
  assert.equal(find(r.root, 'Apps', 'WhatsApp').s, 701 * MB + 100, 'app, data and group end up together');
  assert.equal(find(r.root, 'No detail').s, 1000 * MB);
  assert.deepEqual(r.notices, [{ t: 'stuck', s: 700 * MB, from: 'com.google.photos.mdd.downloads' }]);
});
test('a loose .fslisting, and one compressed on its own', async () => {
  assert.equal((await open('a.fslisting', Buffer.from(listing(9)))).seen, sum);
  assert.equal((await open('a.fslisting.gz', gzipSync(listing(13)))).seen, sum);
});
test('names from the cable win over the guess', async () => {
  const r = await open('a.fslisting', Buffer.from(listing(9)), { [U1]: 'WhatsApp Msg', [U2]: 'WhatsApp Msg', [U3]: 'WhatsApp Msg' });
  assert.equal(find(r.root, 'Apps', 'WhatsApp Msg').s, 701 * MB + 100);
});
test('tells when the file is not valid', async () => {
  await assert.rejects(open('photo.jpg', Buffer.alloc(900, 5)), /FilesystemMeta/);
  await assert.rejects(open('a.zip', Buffer.from('PK\x03\x04' + 'x'.repeat(600))), /zip/);
  const t = tar([['a.fslisting', listing(9)]]);
  await assert.rejects(open('a.tar', t.subarray(0, 900)), /cut short/);
  const z = gzipSync(t);
  await assert.rejects(open('a.tgz', z.subarray(0, z.length - 40)), /cut short/);
});
test('cable mode: the sum matches the disk', () => {
  const r = buildFromUsb({ device: { total: 10e9, free: 4e9 }, skipped: 0, files: [['/DCIM/100APPLE/A.MOV', 1e9], ['/Books/b.pdf', 1e8]], apps: [{ id: 'x.y', name: 'Game', app: 1e9, data: 5e8 }, { id: 'z', name: 'Nothing', app: 0, data: 0 }] });
  assert.equal(r.root.s, 6e9);
  assert.equal(find(r.root, 'iOS and System Data').s, 6e9 - 2.6e9);
  assert.equal(find(r.root, 'Apps', 'Game', 'App').s, 1e9);
  assert.equal(find(r.root, 'Apps', 'Nothing'), undefined);
});
test('cable mode: copies for iCloud are not counted twice, and iOS goes apart', () => {
  const G = 1e9, c = '/PhotoData/CPL/storage/filecache/';
  const r = buildFromUsb({ device: { total: 100 * G, free: 20 * G, disk: { TotalSystemCapacity: 8 * G } }, apps: [], files: [
    ['/DCIM/100APPLE/A.MOV', 8 * G, 7999999999], ['/DCIM/100APPLE/B.HEIC', G, 999], [c + 'x/1.mov', 8 * G, 7999999999], [c + 'x/2.mov', 8 * G, 7999999999], [c + 'y/3.heic', G, 998]] });
  assert.equal(find(r.root, 'Photos and videos').s, 18 * G, 'one copy per original is left out, and only with the exact size');
  assert.deepEqual(r.notices, [{ t: 'copies', s: 8 * G }]);
  assert.equal(find(r.root, 'iOS').s, 8 * G);
  assert.equal(find(r.root, 'System Data and others').s, (80 - 18 - 8) * G);
});
test('a real iOS 27 layout: links and copies count once, and the totals are the ones of the report', async () => {
  const G = 1e9, M = V + 'mobile/Media/';
  const vol = (total, used, free, rows) => `Version:\t1023.40.3\nHashed:\tNO\nTotal:\t${total}\nUsed:\t${used}\nFree:\t${free}\n-----\nSize-On-Disk\tFile-Size\tCompression\tFS-Purgeable-Flags\tatime\tmtime\tbtime\tMode\tUID\tGID\tInode-ID\tFile-Flags\tPath\n-----\n<BEGIN>\n`
    + rows.map(([p, disk, exact, inode]) => [disk, exact, '-', 0, 1, 1, 1, 33188, 501, 501, inode, 0, p].join('\t')).join('\n') + '\n<END>\n';
  const user = vol(100 * G, 30 * G, 60 * G, [
    [M + 'PhotoData/CPL/storage/filecache/a.mov', 8 * G, 7999999999, 11], [M + 'DCIM/100APPLE/A.MOV', 8 * G, 7999999999, 12],
    [M + 'DCIM/100APPLE/CLOUD.HEIC', 0, 4999, 13], [M + 'PhotoData/CPL/storage/filecache/b.heic', 2 * G, 4999, 14],
    [V + 'mobile/Library/x', 15 * G, 1, 15], [V + 'mobile/Library/y', 15 * G, 1, 15]]);
  const sys = vol(100 * G, 9 * G, 60 * G, [['/usr/a', 5 * G, 1, '1152921500312421634'], ['/usr/b', 4 * G, 1, '1152921500312421635']]);
  const r = await open('r.tgz', gzipSync(tar([['x/mobile.fslisting', user], ['x/sys.fslisting', sys]])));
  assert.equal(r.seen, 34 * G);
  assert.equal(find(r.root, 'Photos and videos').s, 10 * G, 'the copy of a photo that is only in iCloud does take space');
  assert.deepEqual([r.used, r.device.total, r.device.free], [40 * G, 100 * G, 60 * G]);
  assert.equal(find(r.root, 'No detail').s, 6 * G);
  assert.deepEqual(r.notices, [{ t: 'copies', s: 8 * G }]);
  assert.equal(r.skipped, 0);
});
test('a UUID in a system path is not taken for an app', () => {
  assert.equal(classify(`${V}containers/Data/System/${U1}/x`, newContext())[0], 'System Data');
  assert.equal(classify('/var/mobile/Media/DCIM/100APPLE/a.heic', newContext())[0], 'Photos and videos');
});
test('the script of the interface parses, and every id it looks for exists', () => {
  const ui = /<script id="ui">([\s\S]*?)<\/script>/.exec(html)[1];
  new Function(ui);
  const ids = new Set([...html.matchAll(/ id="([\w-]+)"/g)].map(m => m[1]));
  for (const [, id] of ui.matchAll(/\$\('#([\w-]+)/g)) assert.ok(ids.has(id), id);
});
test('a million files are read in reasonable time', async () => {
  async function* gen() { const e = new TextEncoder(); for (let i = 0; i < 1000; i++) { let s = ''; for (let j = 0; j < 1000; j++) s += row(13, `${V}mobile/Library/Caches/c${i % 50}/d${j % 20}/f${i}-${j}`, 1000 * j) + '\n'; yield e.encode(s); } }
  const t = Date.now();
  const r = await buildFromReport([{ name: 'a.fslisting', it: gen() }]);
  assert.equal(r.rows, 1e6);
  assert.ok(Date.now() - t < 20000, `${Date.now() - t} ms`);
  console.log(`  1,000,000 rows in ${Date.now() - t} ms`);
});
