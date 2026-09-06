// Requires Node.js and the sharp package. Run from any working directory.
const fs = require('node:fs');
const path = require('node:path');
const sharp = require('sharp');

const assets = path.join(__dirname, '..', 'assets');
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];

async function main() {
  const svg = fs.readFileSync(path.join(assets, 'tray.svg'));
  const images = await Promise.all(sizes.map(size =>
    // Rasterize the vector separately at each size instead of resizing a bitmap.
    sharp(svg, { density: 72 * size / 32 }).png().toBuffer()
  ));
  const directory = Buffer.alloc(6 + 16 * sizes.length);
  directory.writeUInt16LE(1, 2);
  directory.writeUInt16LE(sizes.length, 4);
  let offset = directory.length;
  sizes.forEach((size, index) => {
    const entry = 6 + 16 * index;
    directory[entry] = size === 256 ? 0 : size;
    directory[entry + 1] = size === 256 ? 0 : size;
    directory.writeUInt16LE(1, entry + 4);
    directory.writeUInt16LE(32, entry + 6);
    directory.writeUInt32LE(images[index].length, entry + 8);
    directory.writeUInt32LE(offset, entry + 12);
    offset += images[index].length;
  });
  fs.writeFileSync(path.join(assets, 'tray.ico'), Buffer.concat([directory, ...images]));
  console.log(`Generated tray.ico: ${sizes.join(', ')} px`);
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
