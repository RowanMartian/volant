// Writes crates/js/src/decomp.bin: what `String.prototype.normalize` needs, from the
// Unicode data of the Node.js that runs this.
//
//   node scripts/unicode/decomp.js crates/js/src/decomp.bin
//
// Numbers are varints. First the characters that decompose (Hangul syllables aside): how
// many, then for each its distance from the one before; its length times four, plus 1 if
// only NFKC/NFKD do it, plus 2 if NFC puts it together again; and the code points it
// becomes. (One that has both kinds is there twice.) Then the marks that are put in
// order: how many, then distance and class.
const fs = require('fs')
const out = []
const num = n => { while (n > 127) { out.push((n & 127) | 128); n >>>= 7 } out.push(n) }
const cps = s => [...s].map(c => c.codePointAt(0))
const chars = []
for (let i = 0; i < 0x110000; i++) if (!(i >= 0xd800 && i < 0xe000) && !(i >= 0xac00 && i < 0xd7a4)) chars.push(i)
const rows = []
for (const i of chars) {
  const c = String.fromCodePoint(i), d = c.normalize('NFD'), k = c.normalize('NFKD')
  if (d !== c) rows.push([i, cps(d), 0 + (cps(d).length > 1 && d.normalize('NFC') === c ? 2 : 0)])
  if (k !== d) rows.push([i, cps(k), 1])
}
num(rows.length)
let last = 0
for (const [i, d, f] of rows) { num(i - last); last = i; num(d.length * 4 + f); d.forEach(num) }
// A mark's class shows in how it's ordered against others: two trade places when the
// first one's class is higher (and neither is 0).
const swaps = (a, b) => { const s = String.fromCodePoint(a) + String.fromCodePoint(b); const t = s.normalize('NFD'); return t !== s && t === String.fromCodePoint(b) + String.fromCodePoint(a) }
const marks = chars.filter(i => /\p{M}/u.test(String.fromCodePoint(i)) && String.fromCodePoint(i).normalize('NFD') === String.fromCodePoint(i) && (swaps(0x345, i) || swaps(i, 0x334) || i === 0x345 || i === 0x334))
const kinds = [] // one of each class, in order
for (const m of marks) {
  let at = 0
  while (at < kinds.length && swaps(m, kinds[at])) at++
  if (at === kinds.length || swaps(kinds[at], m)) kinds.splice(at, 0, m)
}
num(marks.length)
last = 0
for (const m of marks) { num(m - last); last = m; num(1 + kinds.findIndex(k => !swaps(m, k) && !swaps(k, m))) }
fs.writeFileSync(process.argv[2], Buffer.from(out))
console.log(rows.length, 'characters,', marks.length, 'marks of', kinds.length, 'classes,', out.length, 'bytes')
