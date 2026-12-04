//! HTML 4.01 named entities and HTML5 single-character entities below U+0500.
//! https://www.w3.org/TR/html401/sgml/entities.html
//! The HTML 4.01 values take precedence when an HTML5 value differs.

pub(super) const MAX_NAME_LEN: usize = 22;

// The names are case-sensitive and sorted by byte order.
#[rustfmt::skip]
const HTML_ENTITIES: &[(&str, char)] = &[
    ("AElig", 'Æ'), ("AMP", '&'), ("Aacute", 'Á'), ("Abreve", 'Ă'), ("Acirc", 'Â'), ("Acy", 'А'),
    ("Agrave", 'À'), ("Alpha", 'Α'), ("Amacr", 'Ā'), ("Aogon", 'Ą'), ("Aring", 'Å'),
    ("Atilde", 'Ã'), ("Auml", 'Ä'), ("Bcy", 'Б'), ("Beta", 'Β'), ("Breve", '˘'), ("CHcy", 'Ч'),
    ("COPY", '©'), ("Cacute", 'Ć'), ("Ccaron", 'Č'), ("Ccedil", 'Ç'), ("Ccirc", 'Ĉ'),
    ("Cdot", 'Ċ'), ("Cedilla", '¸'), ("CenterDot", '·'), ("Chi", 'Χ'), ("DJcy", 'Ђ'),
    ("DScy", 'Ѕ'), ("DZcy", 'Џ'), ("Dagger", '‡'), ("Dcaron", 'Ď'), ("Dcy", 'Д'), ("Delta", 'Δ'),
    ("DiacriticalAcute", '´'), ("DiacriticalDot", '˙'), ("DiacriticalDoubleAcute", '˝'),
    ("DiacriticalGrave", '`'), ("DiacriticalTilde", '˜'), ("Dot", '¨'), ("DoubleDot", '¨'),
    ("DownBreve", '̑'), ("Dstrok", 'Đ'), ("ENG", 'Ŋ'), ("ETH", 'Ð'), ("Eacute", 'É'),
    ("Ecaron", 'Ě'), ("Ecirc", 'Ê'), ("Ecy", 'Э'), ("Edot", 'Ė'), ("Egrave", 'È'), ("Emacr", 'Ē'),
    ("Eogon", 'Ę'), ("Epsilon", 'Ε'), ("Eta", 'Η'), ("Euml", 'Ë'), ("Fcy", 'Ф'), ("GJcy", 'Ѓ'),
    ("GT", '>'), ("Gamma", 'Γ'), ("Gammad", 'Ϝ'), ("Gbreve", 'Ğ'), ("Gcedil", 'Ģ'), ("Gcirc", 'Ĝ'),
    ("Gcy", 'Г'), ("Gdot", 'Ġ'), ("HARDcy", 'Ъ'), ("Hacek", 'ˇ'), ("Hat", '^'), ("Hcirc", 'Ĥ'),
    ("Hstrok", 'Ħ'), ("IEcy", 'Е'), ("IJlig", 'Ĳ'), ("IOcy", 'Ё'), ("Iacute", 'Í'), ("Icirc", 'Î'),
    ("Icy", 'И'), ("Idot", 'İ'), ("Igrave", 'Ì'), ("Imacr", 'Ī'), ("Iogon", 'Į'), ("Iota", 'Ι'),
    ("Itilde", 'Ĩ'), ("Iukcy", 'І'), ("Iuml", 'Ï'), ("Jcirc", 'Ĵ'), ("Jcy", 'Й'), ("Jsercy", 'Ј'),
    ("Jukcy", 'Є'), ("KHcy", 'Х'), ("KJcy", 'Ќ'), ("Kappa", 'Κ'), ("Kcedil", 'Ķ'), ("Kcy", 'К'),
    ("LJcy", 'Љ'), ("LT", '<'), ("Lacute", 'Ĺ'), ("Lambda", 'Λ'), ("Lcaron", 'Ľ'), ("Lcedil", 'Ļ'),
    ("Lcy", 'Л'), ("Lmidot", 'Ŀ'), ("Lstrok", 'Ł'), ("Mcy", 'М'), ("Mu", 'Μ'), ("NJcy", 'Њ'),
    ("Nacute", 'Ń'), ("Ncaron", 'Ň'), ("Ncedil", 'Ņ'), ("Ncy", 'Н'), ("NewLine", '\u{a}'),
    ("NonBreakingSpace", '\u{a0}'), ("Ntilde", 'Ñ'), ("Nu", 'Ν'), ("OElig", 'Œ'), ("Oacute", 'Ó'),
    ("Ocirc", 'Ô'), ("Ocy", 'О'), ("Odblac", 'Ő'), ("Ograve", 'Ò'), ("Omacr", 'Ō'), ("Omega", 'Ω'),
    ("Omicron", 'Ο'), ("Oslash", 'Ø'), ("Otilde", 'Õ'), ("Ouml", 'Ö'), ("Pcy", 'П'), ("Phi", 'Φ'),
    ("Pi", 'Π'), ("PlusMinus", '±'), ("Prime", '″'), ("Psi", 'Ψ'), ("QUOT", '"'), ("REG", '®'),
    ("Racute", 'Ŕ'), ("Rcaron", 'Ř'), ("Rcedil", 'Ŗ'), ("Rcy", 'Р'), ("Rho", 'Ρ'), ("SHCHcy", 'Щ'),
    ("SHcy", 'Ш'), ("SOFTcy", 'Ь'), ("Sacute", 'Ś'), ("Scaron", 'Š'), ("Scedil", 'Ş'),
    ("Scirc", 'Ŝ'), ("Scy", 'С'), ("Sigma", 'Σ'), ("THORN", 'Þ'), ("TSHcy", 'Ћ'), ("TScy", 'Ц'),
    ("Tab", '\u{9}'), ("Tau", 'Τ'), ("Tcaron", 'Ť'), ("Tcedil", 'Ţ'), ("Tcy", 'Т'), ("Theta", 'Θ'),
    ("Tstrok", 'Ŧ'), ("Uacute", 'Ú'), ("Ubrcy", 'Ў'), ("Ubreve", 'Ŭ'), ("Ucirc", 'Û'),
    ("Ucy", 'У'), ("Udblac", 'Ű'), ("Ugrave", 'Ù'), ("Umacr", 'Ū'), ("UnderBar", '_'),
    ("Uogon", 'Ų'), ("Upsi", 'ϒ'), ("Upsilon", 'Υ'), ("Uring", 'Ů'), ("Utilde", 'Ũ'),
    ("Uuml", 'Ü'), ("Vcy", 'В'), ("VerticalLine", '|'), ("Wcirc", 'Ŵ'), ("Xi", 'Ξ'), ("YAcy", 'Я'),
    ("YIcy", 'Ї'), ("YUcy", 'Ю'), ("Yacute", 'Ý'), ("Ycirc", 'Ŷ'), ("Ycy", 'Ы'), ("Yuml", 'Ÿ'),
    ("ZHcy", 'Ж'), ("Zacute", 'Ź'), ("Zcaron", 'Ž'), ("Zcy", 'З'), ("Zdot", 'Ż'), ("Zeta", 'Ζ'),
    ("aacute", 'á'), ("abreve", 'ă'), ("acirc", 'â'), ("acute", '´'), ("acy", 'а'), ("aelig", 'æ'),
    ("agrave", 'à'), ("alefsym", 'ℵ'), ("alpha", 'α'), ("amacr", 'ā'), ("amp", '&'), ("and", '∧'),
    ("ang", '∠'), ("angst", 'Å'), ("aogon", 'ą'), ("apos", '\''), ("aring", 'å'), ("ast", '*'),
    ("asymp", '≈'), ("atilde", 'ã'), ("auml", 'ä'), ("backepsilon", '϶'), ("bcy", 'б'),
    ("bdquo", '„'), ("bepsi", '϶'), ("beta", 'β'), ("breve", '˘'), ("brvbar", '¦'), ("bsol", '\\'),
    ("bull", '•'), ("cacute", 'ć'), ("cap", '∩'), ("caron", 'ˇ'), ("ccaron", 'č'), ("ccedil", 'ç'),
    ("ccirc", 'ĉ'), ("cdot", 'ċ'), ("cedil", '¸'), ("cent", '¢'), ("centerdot", '·'),
    ("chcy", 'ч'), ("chi", 'χ'), ("circ", 'ˆ'), ("circledR", '®'), ("clubs", '♣'), ("colon", ':'),
    ("comma", ','), ("commat", '@'), ("cong", '≅'), ("copy", '©'), ("crarr", '↵'), ("cup", '∪'),
    ("curren", '¤'), ("dArr", '⇓'), ("dagger", '†'), ("darr", '↓'), ("dblac", '˝'),
    ("dcaron", 'ď'), ("dcy", 'д'), ("deg", '°'), ("delta", 'δ'), ("diams", '♦'), ("die", '¨'),
    ("digamma", 'ϝ'), ("div", '÷'), ("divide", '÷'), ("djcy", 'ђ'), ("dollar", '$'), ("dot", '˙'),
    ("dscy", 'ѕ'), ("dstrok", 'đ'), ("dzcy", 'џ'), ("eacute", 'é'), ("ecaron", 'ě'),
    ("ecirc", 'ê'), ("ecy", 'э'), ("edot", 'ė'), ("egrave", 'è'), ("emacr", 'ē'), ("empty", '∅'),
    ("emsp", '\u{2003}'), ("eng", 'ŋ'), ("ensp", '\u{2002}'), ("eogon", 'ę'), ("epsi", 'ε'),
    ("epsilon", 'ε'), ("epsiv", 'ϵ'), ("equals", '='), ("equiv", '≡'), ("eta", 'η'), ("eth", 'ð'),
    ("euml", 'ë'), ("euro", '€'), ("excl", '!'), ("exist", '∃'), ("fcy", 'ф'), ("fnof", 'ƒ'),
    ("forall", '∀'), ("frac12", '½'), ("frac14", '¼'), ("frac34", '¾'), ("frasl", '⁄'),
    ("gacute", 'ǵ'), ("gamma", 'γ'), ("gammad", 'ϝ'), ("gbreve", 'ğ'), ("gcirc", 'ĝ'),
    ("gcy", 'г'), ("gdot", 'ġ'), ("ge", '≥'), ("gjcy", 'ѓ'), ("grave", '`'), ("gt", '>'),
    ("hArr", '⇔'), ("half", '½'), ("hardcy", 'ъ'), ("harr", '↔'), ("hcirc", 'ĥ'), ("hearts", '♥'),
    ("hellip", '…'), ("hstrok", 'ħ'), ("iacute", 'í'), ("icirc", 'î'), ("icy", 'и'), ("iecy", 'е'),
    ("iexcl", '¡'), ("igrave", 'ì'), ("ijlig", 'ĳ'), ("imacr", 'ī'), ("image", 'ℑ'),
    ("imath", 'ı'), ("imped", 'Ƶ'), ("infin", '∞'), ("inodot", 'ı'), ("int", '∫'), ("iocy", 'ё'),
    ("iogon", 'į'), ("iota", 'ι'), ("iquest", '¿'), ("isin", '∈'), ("itilde", 'ĩ'), ("iukcy", 'і'),
    ("iuml", 'ï'), ("jcirc", 'ĵ'), ("jcy", 'й'), ("jmath", 'ȷ'), ("jsercy", 'ј'), ("jukcy", 'є'),
    ("kappa", 'κ'), ("kappav", 'ϰ'), ("kcedil", 'ķ'), ("kcy", 'к'), ("kgreen", 'ĸ'), ("khcy", 'х'),
    ("kjcy", 'ќ'), ("lArr", '⇐'), ("lacute", 'ĺ'), ("lambda", 'λ'), ("lang", '〈'), ("laquo", '«'),
    ("larr", '←'), ("lbrace", '{'), ("lbrack", '['), ("lcaron", 'ľ'), ("lcedil", 'ļ'),
    ("lceil", '⌈'), ("lcub", '{'), ("lcy", 'л'), ("ldquo", '“'), ("le", '≤'), ("lfloor", '⌊'),
    ("ljcy", 'љ'), ("lmidot", 'ŀ'), ("lowast", '∗'), ("lowbar", '_'), ("loz", '◊'), ("lpar", '('),
    ("lrm", '\u{200e}'), ("lsaquo", '‹'), ("lsqb", '['), ("lsquo", '‘'), ("lstrok", 'ł'),
    ("lt", '<'), ("macr", '¯'), ("mcy", 'м'), ("mdash", '—'), ("micro", 'µ'), ("midast", '*'),
    ("middot", '·'), ("minus", '−'), ("mu", 'μ'), ("nabla", '∇'), ("nacute", 'ń'), ("napos", 'ŉ'),
    ("nbsp", '\u{a0}'), ("ncaron", 'ň'), ("ncedil", 'ņ'), ("ncy", 'н'), ("ndash", '–'),
    ("ne", '≠'), ("ni", '∋'), ("njcy", 'њ'), ("not", '¬'), ("notin", '∉'), ("nsub", '⊄'),
    ("ntilde", 'ñ'), ("nu", 'ν'), ("num", '#'), ("oacute", 'ó'), ("ocirc", 'ô'), ("ocy", 'о'),
    ("odblac", 'ő'), ("oelig", 'œ'), ("ogon", '˛'), ("ograve", 'ò'), ("ohm", 'Ω'), ("oline", '‾'),
    ("omacr", 'ō'), ("omega", 'ω'), ("omicron", 'ο'), ("oplus", '⊕'), ("or", '∨'), ("ordf", 'ª'),
    ("ordm", 'º'), ("oslash", 'ø'), ("otilde", 'õ'), ("otimes", '⊗'), ("ouml", 'ö'), ("para", '¶'),
    ("part", '∂'), ("pcy", 'п'), ("percnt", '%'), ("period", '.'), ("permil", '‰'), ("perp", '⊥'),
    ("phi", 'φ'), ("phiv", 'ϕ'), ("pi", 'π'), ("piv", 'ϖ'), ("plus", '+'), ("plusmn", '±'),
    ("pm", '±'), ("pound", '£'), ("prime", '′'), ("prod", '∏'), ("prop", '∝'), ("psi", 'ψ'),
    ("quest", '?'), ("quot", '"'), ("rArr", '⇒'), ("racute", 'ŕ'), ("radic", '√'), ("rang", '〉'),
    ("raquo", '»'), ("rarr", '→'), ("rbrace", '}'), ("rbrack", ']'), ("rcaron", 'ř'),
    ("rcedil", 'ŗ'), ("rceil", '⌉'), ("rcub", '}'), ("rcy", 'р'), ("rdquo", '”'), ("real", 'ℜ'),
    ("reg", '®'), ("rfloor", '⌋'), ("rho", 'ρ'), ("rhov", 'ϱ'), ("ring", '˚'), ("rlm", '\u{200f}'),
    ("rpar", ')'), ("rsaquo", '›'), ("rsqb", ']'), ("rsquo", '’'), ("sacute", 'ś'), ("sbquo", '‚'),
    ("scaron", 'š'), ("scedil", 'ş'), ("scirc", 'ŝ'), ("scy", 'с'), ("sdot", '⋅'), ("sect", '§'),
    ("semi", ';'), ("shchcy", 'щ'), ("shcy", 'ш'), ("shy", '\u{ad}'), ("sigma", 'σ'),
    ("sigmaf", 'ς'), ("sigmav", 'ς'), ("sim", '∼'), ("softcy", 'ь'), ("sol", '/'), ("spades", '♠'),
    ("straightepsilon", 'ϵ'), ("straightphi", 'ϕ'), ("strns", '¯'), ("sub", '⊂'), ("sube", '⊆'),
    ("sum", '∑'), ("sup", '⊃'), ("sup1", '¹'), ("sup2", '²'), ("sup3", '³'), ("supe", '⊇'),
    ("szlig", 'ß'), ("tau", 'τ'), ("tcaron", 'ť'), ("tcedil", 'ţ'), ("tcy", 'т'), ("there4", '∴'),
    ("theta", 'θ'), ("thetasym", 'ϑ'), ("thetav", 'ϑ'), ("thinsp", '\u{2009}'), ("thorn", 'þ'),
    ("tilde", '˜'), ("times", '×'), ("trade", '™'), ("tscy", 'ц'), ("tshcy", 'ћ'), ("tstrok", 'ŧ'),
    ("uArr", '⇑'), ("uacute", 'ú'), ("uarr", '↑'), ("ubrcy", 'ў'), ("ubreve", 'ŭ'), ("ucirc", 'û'),
    ("ucy", 'у'), ("udblac", 'ű'), ("ugrave", 'ù'), ("umacr", 'ū'), ("uml", '¨'), ("uogon", 'ų'),
    ("upsi", 'υ'), ("upsih", 'ϒ'), ("upsilon", 'υ'), ("uring", 'ů'), ("utilde", 'ũ'),
    ("uuml", 'ü'), ("varepsilon", 'ϵ'), ("varkappa", 'ϰ'), ("varphi", 'ϕ'), ("varpi", 'ϖ'),
    ("varrho", 'ϱ'), ("varsigma", 'ς'), ("vartheta", 'ϑ'), ("vcy", 'в'), ("verbar", '|'),
    ("vert", '|'), ("wcirc", 'ŵ'), ("weierp", '℘'), ("xi", 'ξ'), ("yacute", 'ý'), ("yacy", 'я'),
    ("ycirc", 'ŷ'), ("ycy", 'ы'), ("yen", '¥'), ("yicy", 'ї'), ("yucy", 'ю'), ("yuml", 'ÿ'),
    ("zacute", 'ź'), ("zcaron", 'ž'), ("zcy", 'з'), ("zdot", 'ż'), ("zeta", 'ζ'), ("zhcy", 'ж'),
    ("zwj", '\u{200d}'), ("zwnj", '\u{200c}'),
];

pub(super) fn decode(name: &str) -> Option<char> {
    HTML_ENTITIES
        .binary_search_by_key(&name, |&(entity, _)| entity)
        .ok()
        .map(|index| HTML_ENTITIES[index].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_entities_are_sorted_unique_and_resolve_to_their_characters() {
        assert_eq!(HTML_ENTITIES.len(), 557);
        assert!(HTML_ENTITIES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for &(name, character) in HTML_ENTITIES {
            assert_eq!(decode(name), Some(character), "{name}");
        }
        assert_eq!(decode("EACUTE"), None);
        assert_eq!(
            HTML_ENTITIES.iter().map(|(name, _)| name.len()).max(),
            Some(MAX_NAME_LEN)
        );
    }
}
