.pragma library

// Clusters: a letter with the marks, joiners and Khmer subscripts that ride it, so no cut ever lands between them.
// Sample input: charsOf("\u179F\u17D2\u178F\u17D2\u179A\u17B8.pdf") answers five elements, the first the whole Khmer cluster.

// Every nonspacing and enclosing mark of Unicode 15.1 past U+02FF, with the Khmer vowel signs that ride their base.
var MARKS = "300-36f 483-489 591-5bd 5bf 5c1-5c2 5c4-5c5 5c7 610-61a 64b-65f 670 6d6-6dc 6df-6e4 6e7-6e8 6ea-6ed 711 730-74a " +
    "7a6-7b0 7eb-7f3 7fd 816-819 81b-823 825-827 829-82d 859-85b 898-89f 8ca-8e1 8e3-902 93a 93c 941-948 94d 951-957 " +
    "962-963 981 9bc 9c1-9c4 9cd 9e2-9e3 9fe a01-a02 a3c a41-a42 a47-a48 a4b-a4d a51 a70-a71 a75 a81-a82 abc ac1-ac5 " +
    "ac7-ac8 acd ae2-ae3 afa-aff b01 b3c b3f b41-b44 b4d b55-b56 b62-b63 b82 bc0 bcd c00 c04 c3c c3e-c40 c46-c48 c4a-c4d " +
    "c55-c56 c62-c63 c81 cbc cbf cc6 ccc-ccd ce2-ce3 d00-d01 d3b-d3c d41-d44 d4d d62-d63 d81 dca dd2-dd4 dd6 e31 e34-e3a " +
    "e47-e4e eb1 eb4-ebc ec8-ece f18-f19 f35 f37 f39 f71-f7e f80-f84 f86-f87 f8d-f97 f99-fbc fc6 102d-1030 1032-1037 " +
    "1039-103a 103d-103e 1058-1059 105e-1060 1071-1074 1082 1085-1086 108d 109d 135d-135f 1712-1714 1732-1733 1752-1753 " +
    "1772-1773 17b4-17d3 17dd 180b-180d 180f 1885-1886 18a9 1920-1922 1927-1928 1932 1939-193b 1a17-1a18 1a1b 1a56 " +
    "1a58-1a5e 1a60 1a62 1a65-1a6c 1a73-1a7c 1a7f 1ab0-1ace 1b00-1b03 1b34 1b36-1b3a 1b3c 1b42 1b6b-1b73 1b80-1b81 " +
    "1ba2-1ba5 1ba8-1ba9 1bab-1bad 1be6 1be8-1be9 1bed 1bef-1bf1 1c2c-1c33 1c36-1c37 1cd0-1cd2 1cd4-1ce0 1ce2-1ce8 1ced " +
    "1cf4 1cf8-1cf9 1dc0-1dff 20d0-20f0 2cef-2cf1 2d7f 2de0-2dff 302a-302d 3099-309a a66f-a672 a674-a67d a69e-a69f " +
    "a6f0-a6f1 a802 a806 a80b a825-a826 a82c a8c4-a8c5 a8e0-a8f1 a8ff a926-a92d a947-a951 a980-a982 a9b3 a9b6-a9b9 " +
    "a9bc-a9bd a9e5 aa29-aa2e aa31-aa32 aa35-aa36 aa43 aa4c aa7c aab0 aab2-aab4 aab7-aab8 aabe-aabf aac1 aaec-aaed aaf6 " +
    "abe5 abe8 abed fb1e fe00-fe0f fe20-fe2f 101fd 102e0 10376-1037a 10a01-10a03 10a05-10a06 10a0c-10a0f 10a38-10a3a 10a3f " +
    "10ae5-10ae6 10d24-10d27 10eab-10eac 10efd-10eff 10f46-10f50 10f82-10f85 11001 11038-11046 11070 11073-11074 " +
    "1107f-11081 110b3-110b6 110b9-110ba 110c2 11100-11102 11127-1112b 1112d-11134 11173 11180-11181 111b6-111be " +
    "111c9-111cc 111cf 1122f-11231 11234 11236-11237 1123e 11241 112df 112e3-112ea 11300-11301 1133b-1133c 11340 " +
    "11366-1136c 11370-11374 11438-1143f 11442-11444 11446 1145e 114b3-114b8 114ba 114bf-114c0 114c2-114c3 115b2-115b5 " +
    "115bc-115bd 115bf-115c0 115dc-115dd 11633-1163a 1163d 1163f-11640 116ab 116ad 116b0-116b5 116b7 1171d-1171f " +
    "11722-11725 11727-1172b 1182f-11837 11839-1183a 1193b-1193c 1193e 11943 119d4-119d7 119da-119db 119e0 11a01-11a0a " +
    "11a33-11a38 11a3b-11a3e 11a47 11a51-11a56 11a59-11a5b 11a8a-11a96 11a98-11a99 11c30-11c36 11c38-11c3d 11c3f " +
    "11c92-11ca7 11caa-11cb0 11cb2-11cb3 11cb5-11cb6 11d31-11d36 11d3a 11d3c-11d3d 11d3f-11d45 11d47 11d90-11d91 11d95 " +
    "11d97 11ef3-11ef4 11f00-11f01 11f36-11f3a 11f40 11f42 13440 13447-13455 16af0-16af4 16b30-16b36 16f4f 16f8f-16f92 " +
    "16fe4 1bc9d-1bc9e 1cf00-1cf2d 1cf30-1cf46 1d167-1d169 1d17b-1d182 1d185-1d18b 1d1aa-1d1ad 1d242-1d244 1da00-1da36 " +
    "1da3b-1da6c 1da75 1da84 1da9b-1da9f 1daa1-1daaf 1e000-1e006 1e008-1e018 1e01b-1e021 1e023-1e024 1e026-1e02a 1e08f " +
    "1e130-1e136 1e2ae 1e2ec-1e2ef 1e4ec-1e4ef 1e8d0-1e8d6 1e944-1e94a e0100-e01ef"

// Where each script's ten digits start.
var DIGITS = [0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0, 0xF20,
              0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900,
              0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10]

// Scripts whose fallback face stacks marks and whose advance is not one cell: Indic, Thai, Myanmar, Khmer and their neighbours.
var TALL_RANGES = [[0x0900, 0x10FF], [0x1200, 0x1CFF], [0xA800, 0xABFF], [0x11000, 0x11FFF]]

// The Khmer sign that turns the consonant after it into a subscript.
var COENG = 0x17D2

// Parsed on the first name past Latin, so a plain listing never pays for it.
var markStarts = null
var markEnds = null

function parseMarks() {
    markStarts = []
    markEnds = []
    MARKS.split(" ").forEach(function (range) {
        var ends = range.split("-")
        markStarts.push(parseInt(ends[0], 16))
        markEnds.push(parseInt(ends[ends.length - 1], 16))
    })
}

// True for a mark that paints over, under or around the letter before it.
function isMark(cp) {
    if (cp < 0x0300) return false
    if (markStarts === null) parseMarks()
    var low = 0, high = markStarts.length - 1
    while (low <= high) {
        var mid = (low + high) >> 1
        if (cp < markStarts[mid]) high = mid - 1
        else if (cp > markEnds[mid]) low = mid + 1
        else return true
    }
    return false
}

// ZWSP, the joiners, the direction marks, the invisible operators and the BOM paint nothing.
function isZeroWidth(cp) {
    return cp >= 0x200B && cp <= 0x200F || cp >= 0x2060 && cp <= 0x2064 || cp === 0xFEFF
}

function isDigit(cp) {
    return DIGITS.some(function (zero) { return cp >= zero && cp <= zero + 9 })
}

// True when some tall script writes the text, so its lines need more room and its widths come from the font.
function isTall(text) {
    var s = String(text)
    for (var i = 0; i < s.length; i++) {
        var cp = s.codePointAt(i)
        if (cp > 0xFFFF) i++
        for (var j = 0; j < TALL_RANGES.length; j++)
            if (cp >= TALL_RANGES[j][0] && cp <= TALL_RANGES[j][1]) return true
    }
    return false
}

// The walk pairs surrogates, so a cut never splits a code point, and a mark never orphans from its letter.
function charsOf(text) {
    var out = [], subscript = false
    for (var i = 0; i < text.length; i++) {
        var cp = text.codePointAt(i), ch = cp > 0xFFFF ? text.substr(i, 2) : text.charAt(i)
        if (cp > 0xFFFF) i++
        // ZWNJ and ZWJ shape their neighbours, so they ride too; a coeng takes the consonant after it along.
        var rides = cp === 0x200C || cp === 0x200D || isMark(cp) || subscript && cp >= 0x1780 && cp <= 0x17B3
        subscript = cp === COENG
        if (rides && out.length > 0) out[out.length - 1] += ch
        else out.push(ch)
    }
    return out
}
