import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';

const html = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
const core = /<script id="core">([\s\S]*?)<\/script>/.exec(html)[1];
const { construirInforme, construirUSB, clasificar, contexto } = new Function(core + ';return {construirInforme, construirUSB, clasificar, contexto}')();

const U1 = 'AAAAAAAA-1111-2222-3333-444444444444', U2 = 'BBBBBBBB-1111-2222-3333-444444444444', U3 = 'CCCCCCCC-1111-2222-3333-444444444444';
const fila = (col, ruta, tam) => [tam, ...Array(col - 2).fill('0'), ruta, 'extra'].join('\t');
const MB = 1e6, V = '/private/var/';
const datos = [
  [V + 'mobile/Media/DCIM/100APPLE/IMG_1.HEIC', 3 * MB], [V + 'mobile/Media/DCIM/100APPLE/IMG_1.MOV', 2 * MB],
  [V + 'mobile/Media/DCIM/100APPLE/IMG_2.MOV', 900 * MB],
  [V + `containers/Bundle/Application/${U1}/WhatsApp.app/WhatsApp`, 200 * MB],
  [V + `mobile/Containers/Data/Application/${U2}/Library/SplashBoard/Snapshots/sceneID:net.whatsapp.WhatsApp-default/a.ktx`, 1 * MB],
  [V + `mobile/Containers/Shared/AppGroup/${U3}/Library/Preferences/group.net.whatsapp.WhatsApp.shared.plist`, 100],
  [V + `mobile/Containers/Shared/AppGroup/${U3}/Message/Media/v.mp4`, 500 * MB],
  [V + 'mobile/Library/Caches/com.apple.cache_delete/com.apple.X.discardedCaches/77/com.google.photos.mdd.downloads/f', 700 * MB],
  ['/System/Library/algo', 50 * MB],
];
const suma = datos.reduce((t, d) => t + d[1], 0);
const listado = col => `Volume:\t/private/var/mobile\nUsed:\t${suma + 1000 * MB}\nsize\totra\n` + datos.map(d => fila(col, ...d)).join('\n') + '\n';
function tar(archivos) {
  const b = [];
  for (const [n, t] of archivos) {
    const c = Buffer.from(t), h = Buffer.alloc(512);
    h.write(n, 0); h.write(c.length.toString(8).padStart(11, '0'), 124); h.write('0', 156); h.write('ustar', 257);
    b.push(h, c, Buffer.alloc((512 - c.length % 512) % 512));
  }
  return Buffer.concat([...b, Buffer.alloc(1024)]);
}
async function* trozos(b, n = 777) { for (let i = 0; i < b.length; i += n) yield new Uint8Array(b.subarray(i, i + n)); }
const abre = (nombre, b, apps) => construirInforme([{ nombre, it: trozos(b) }], apps);
const busca = (n, ...r) => r.reduce((x, k) => x?.c?.find(h => h.n === k), n);

for (const [ios, col] of [['18', 9], ['27', 13]]) test(`lee el informe comprimido, ruta en columna ${col} (iOS ${ios})`, async () => {
  const r = await abre('FilesystemMeta.tar.gz', gzipSync(tar([['x/README.txt', 'hola'], ['x/private_var_mobile-1.fslisting', listado(col)]])));
  assert.equal(r.visto, suma);
  assert.equal(r.filas, datos.length);
  assert.equal(busca(r.root, 'Fotos y videos', 'Videos').s, 900 * MB);
  assert.equal(busca(r.root, 'Fotos y videos', 'Live Photos (parte en video)').s, 2 * MB);
  assert.equal(busca(r.root, 'Apps', 'WhatsApp').s, 701 * MB + 100, 'app, datos y grupo quedan juntos');
  assert.equal(busca(r.root, 'Sin detalle').s, 1000 * MB);
  assert.deepEqual(r.avisos, [{ t: 'atascada', s: 700 * MB, de: 'com.google.photos.mdd.downloads' }]);
});
test('un .fslisting suelto y también uno comprimido por separado', async () => {
  assert.equal((await abre('a.fslisting', Buffer.from(listado(9)))).visto, suma);
  assert.equal((await abre('a.fslisting.gz', gzipSync(listado(13)))).visto, suma);
});
test('los nombres que entrega el cable ganan a la deducción', async () => {
  const r = await abre('a.fslisting', Buffer.from(listado(9)), { [U1]: 'WhatsApp Msg', [U2]: 'WhatsApp Msg', [U3]: 'WhatsApp Msg' });
  assert.equal(busca(r.root, 'Apps', 'WhatsApp Msg').s, 701 * MB + 100);
});
test('avisa cuando el archivo no sirve', async () => {
  await assert.rejects(abre('foto.jpg', Buffer.alloc(900, 5)), /FilesystemMeta/);
  await assert.rejects(abre('a.zip', Buffer.from('PK\x03\x04' + 'x'.repeat(600))), /zip/);
  const t = tar([['a.fslisting', listado(9)]]);
  await assert.rejects(abre('a.tar', t.subarray(0, 900)), /cortado/);
});
test('modo cable: suma cuadra con el disco', () => {
  const r = construirUSB({ device: { total: 10e9, free: 4e9 }, skipped: 0, files: [['/DCIM/100APPLE/A.MOV', 1e9], ['/Books/b.pdf', 1e8]], apps: [{ id: 'x.y', name: 'Juego', app: 1e9, data: 5e8 }, { id: 'z', name: 'Nada', app: 0, data: 0 }] });
  assert.equal(r.root.s, 6e9);
  assert.equal(busca(r.root, 'iOS y datos del sistema').s, 6e9 - 2.6e9);
  assert.equal(busca(r.root, 'Apps', 'Juego', 'App').s, 1e9);
  assert.equal(busca(r.root, 'Apps', 'Nada'), undefined);
});
test('modo cable: las copias para iCloud no se cuentan dos veces e iOS va aparte', () => {
  const G = 1e9, c = '/PhotoData/CPL/storage/filecache/';
  const r = construirUSB({ device: { total: 100 * G, free: 20 * G, disk: { TotalSystemCapacity: 8 * G } }, apps: [], files: [
    ['/DCIM/100APPLE/A.MOV', 8 * G, 7999999999], ['/DCIM/100APPLE/B.HEIC', G, 999], [c + 'x/1.mov', 8 * G, 7999999999], [c + 'x/2.mov', 8 * G, 7999999999], [c + 'y/3.heic', G, 998]] });
  assert.equal(busca(r.root, 'Fotos y videos').s, 18 * G, 'solo se descuenta una copia por original, y solo con el tamaño exacto');
  assert.deepEqual(r.avisos, [{ t: 'copias', s: 8 * G }]);
  assert.equal(busca(r.root, 'iOS').s, 8 * G);
  assert.equal(busca(r.root, 'Datos del sistema y otros').s, (80 - 18 - 8) * G);
});
test('un UUID en rutas de sistema no se confunde con una app', () => {
  assert.equal(clasificar(`${V}containers/Data/System/${U1}/x`, contexto())[0], 'Datos del sistema');
  assert.equal(clasificar('/var/mobile/Media/DCIM/100APPLE/a.heic', contexto())[0], 'Fotos y videos');
});
test('un millón de archivos se lee en tiempo razonable', async () => {
  async function* gen() { const e = new TextEncoder(); for (let i = 0; i < 1000; i++) { let s = ''; for (let j = 0; j < 1000; j++) s += fila(13, `${V}mobile/Library/Caches/c${i % 50}/d${j % 20}/f${i}-${j}`, 1000 * j) + '\n'; yield e.encode(s); } }
  const t = Date.now();
  const r = await construirInforme([{ nombre: 'a.fslisting', it: gen() }]);
  assert.equal(r.filas, 1e6);
  assert.ok(Date.now() - t < 20000, `${Date.now() - t} ms`);
  console.log(`  1.000.000 filas en ${Date.now() - t} ms`);
});
