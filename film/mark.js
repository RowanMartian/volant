/* The wordmark's outlines, from the site's brand.js. */
const text = require('fs').readFileSync(__dirname + '/../assets/pages/volant.js', 'utf8');
module.exports = new Function(text.slice(text.indexOf('const MARK_D'), text.indexOf('function ')) + '\nreturn { MARK_D, WORD };')();
