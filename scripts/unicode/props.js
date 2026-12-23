// Writes crates/js/src/props.bin: the characters each \p{…} of a regular expression
// means, from the Unicode data of the Node.js that runs this.
//
//   node scripts/unicode/props.js crates/js/src/props.bin
//
// An entry per property: how many names it has and the names, how many boundaries, and
// the boundaries (a set as the code points where it starts and stops, each a varint from
// the one before). All numbers are varints; a name is its length and its bytes.
const fs = require('fs')
const cats = `Cased_Letter LC;Close_Punctuation Pe;Connector_Punctuation Pc;Control Cc cntrl;Currency_Symbol Sc;Dash_Punctuation Pd;Decimal_Number Nd digit;Enclosing_Mark Me;Final_Punctuation Pf;Format Cf;Initial_Punctuation Pi;Letter L;Letter_Number Nl;Line_Separator Zl;Lowercase_Letter Ll;Mark M Combining_Mark;Math_Symbol Sm;Modifier_Letter Lm;Modifier_Symbol Sk;Nonspacing_Mark Mn;Number N;Open_Punctuation Ps;Other C;Other_Letter Lo;Other_Number No;Other_Punctuation Po;Other_Symbol So;Paragraph_Separator Zp;Private_Use Co;Punctuation P punct;Separator Z;Space_Separator Zs;Spacing_Mark Mc;Surrogate Cs;Symbol S;Titlecase_Letter Lt;Unassigned Cn;Uppercase_Letter Lu`
const binary = `ASCII;ASCII_Hex_Digit AHex;Alphabetic Alpha;Assigned;Bidi_Control Bidi_C;Bidi_Mirrored Bidi_M;Case_Ignorable CI;Cased;Changes_When_Casefolded CWCF;Changes_When_Casemapped CWCM;Changes_When_Lowercased CWL;Changes_When_NFKC_Casefolded CWKCF;Changes_When_Titlecased CWT;Changes_When_Uppercased CWU;Dash;Default_Ignorable_Code_Point DI;Deprecated Dep;Diacritic Dia;Emoji;Emoji_Component EComp;Emoji_Modifier EMod;Emoji_Modifier_Base EBase;Emoji_Presentation EPres;Extended_Pictographic ExtPict;Extender Ext;Grapheme_Base Gr_Base;Grapheme_Extend Gr_Ext;Hex_Digit Hex;IDS_Binary_Operator IDSB;IDS_Trinary_Operator IDST;ID_Continue IDC;ID_Start IDS;Ideographic Ideo;Join_Control Join_C;Logical_Order_Exception LOE;Lowercase Lower;Math;Noncharacter_Code_Point NChar;Pattern_Syntax Pat_Syn;Pattern_White_Space Pat_WS;Quotation_Mark QMark;Radical;Regional_Indicator RI;Sentence_Terminal STerm;Soft_Dotted SD;Terminal_Punctuation Term;Unified_Ideograph UIdeo;Uppercase Upper;Variation_Selector VS;White_Space space;XID_Continue XIDC;XID_Start XIDS`
const scripts = `Adlam Adlm;Ahom;Anatolian_Hieroglyphs Hluw;Arabic Arab;Armenian Armn;Avestan Avst;Balinese Bali;Bamum Bamu;Bassa_Vah Bass;Batak Batk;Bengali Beng;Beria_Erfe Berf;Bhaiksuki Bhks;Bopomofo Bopo;Brahmi Brah;Braille Brai;Buginese Bugi;Buhid Buhd;Canadian_Aboriginal Cans;Carian Cari;Caucasian_Albanian Aghb;Chakma Cakm;Cham;Cherokee Cher;Chorasmian Chrs;Common Zyyy;Coptic Copt Qaac;Cuneiform Xsux;Cypriot Cprt;Cypro_Minoan Cpmn;Cyrillic Cyrl;Deseret Dsrt;Devanagari Deva;Dives_Akuru Diak;Dogra Dogr;Duployan Dupl;Egyptian_Hieroglyphs Egyp;Elbasan Elba;Elymaic Elym;Ethiopic Ethi;Garay Gara;Georgian Geor;Glagolitic Glag;Gothic Goth;Grantha Gran;Greek Grek;Gujarati Gujr;Gunjala_Gondi Gong;Gurmukhi Guru;Gurung_Khema Gukh;Han Hani;Hangul Hang;Hanifi_Rohingya Rohg;Hanunoo Hano;Hatran Hatr;Hebrew Hebr;Hiragana Hira;Imperial_Aramaic Armi;Inherited Zinh Qaai;Inscriptional_Pahlavi Phli;Inscriptional_Parthian Prti;Javanese Java;Kaithi Kthi;Kannada Knda;Katakana Kana;Kawi;Kayah_Li Kali;Kharoshthi Khar;Khitan_Small_Script Kits;Khmer Khmr;Khojki Khoj;Khudawadi Sind;Kirat_Rai Krai;Lao Laoo;Latin Latn;Lepcha Lepc;Limbu Limb;Linear_A Lina;Linear_B Linb;Lisu;Lycian Lyci;Lydian Lydi;Mahajani Mahj;Makasar Maka;Malayalam Mlym;Mandaic Mand;Manichaean Mani;Marchen Marc;Masaram_Gondi Gonm;Medefaidrin Medf;Meetei_Mayek Mtei;Mende_Kikakui Mend;Meroitic_Cursive Merc;Meroitic_Hieroglyphs Mero;Miao Plrd;Modi;Mongolian Mong;Mro Mroo;Multani Mult;Myanmar Mymr;Nabataean Nbat;Nag_Mundari Nagm;Nandinagari Nand;New_Tai_Lue Talu;Newa;Nko Nkoo;Nushu Nshu;Nyiakeng_Puachue_Hmong Hmnp;Ogham Ogam;Ol_Chiki Olck;Ol_Onal Onao;Old_Hungarian Hung;Old_Italic Ital;Old_North_Arabian Narb;Old_Permic Perm;Old_Persian Xpeo;Old_Sogdian Sogo;Old_South_Arabian Sarb;Old_Turkic Orkh;Old_Uyghur Ougr;Oriya Orya;Osage Osge;Osmanya Osma;Pahawh_Hmong Hmng;Palmyrene Palm;Pau_Cin_Hau Pauc;Phags_Pa Phag;Phoenician Phnx;Psalter_Pahlavi Phlp;Rejang Rjng;Runic Runr;Samaritan Samr;Saurashtra Saur;Sharada Shrd;Shavian Shaw;Siddham Sidd;Sidetic Sidt;SignWriting Sgnw;Sinhala Sinh;Sogdian Sogd;Sora_Sompeng Sora;Soyombo Soyo;Sundanese Sund;Sunuwar Sunu;Syloti_Nagri Sylo;Syriac Syrc;Tagalog Tglg;Tagbanwa Tagb;Tai_Le Tale;Tai_Tham Lana;Tai_Viet Tavt;Tai_Yo Tayo;Takri Takr;Tamil Taml;Tangsa Tnsa;Tangut Tang;Telugu Telu;Thaana Thaa;Thai;Tibetan Tibt;Tifinagh Tfng;Tirhuta Tirh;Todhri Todr;Tolong_Siki Tols;Toto;Tulu_Tigalari Tutg;Ugaritic Ugar;Unknown Zzzz;Vai Vaii;Vithkuqi Vith;Wancho Wcho;Warang_Citi Wara;Yezidi Yezi;Yi Yiii;Zanabazar_Square Zanb`
const list = s => s.split(';').map(x => x.trim().split(/\s+/)).filter(x => x[0])
const out = []
const num = n => { while (n > 127) { out.push((n & 127) | 128); n >>>= 7 } out.push(n) }
const all = Array.from({ length: 0x110000 }, (_, i) => String.fromCodePoint(i))
function add(names, test) {
  const re = new RegExp(`^\\p{${test}}$`, 'u')
  const edges = []
  let was = false
  for (let i = 0; i < 0x110000; i++) {
    const is = re.test(all[i])
    if (is !== was) edges.push(i)
    was = is
  }
  num(names.length)
  for (const n of names) { num(n.length); for (const c of n) out.push(c.charCodeAt(0)) }
  num(edges.length)
  let last = 0
  for (const e of edges) { num(e - last); last = e }
}
for (const n of list(cats)) add(n.map(x => 'gc=' + x), 'gc=' + n[0])
for (const n of list(binary)) add(n, n[0])
for (const n of list(scripts)) {
  add(n.map(x => 'sc=' + x), 'sc=' + n[0])
  add(n.map(x => 'scx=' + x), 'scx=' + n[0])
}
fs.writeFileSync(process.argv[2], Buffer.from(out))
console.log(out.length, 'bytes')
