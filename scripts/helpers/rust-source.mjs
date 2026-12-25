/**
 * Extract a top-level Rust function item by name, including its full body.
 *
 * Source-scanning tests should not rely on "match until the next newline brace"
 * regular expressions: formatting, comments, or an adjacent item can silently
 * change what they inspect. This matcher locates the function signature and
 * walks its braces while skipping comments, strings, raw strings, and char
 * literals, so nested blocks and literal braces are handled correctly.
 */
export function extractRustFunction(source, name) {
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) {
    throw new Error(`invalid Rust function name: ${name}`);
  }
  const signature = new RegExp(`\\bfn\\s+${name}\\s*(?:<[^<>]*>)?\\s*\\(`, "g");
  let match;
  while ((match = signature.exec(source))) {
    const open = findBodyOpen(source, signature.lastIndex);
    if (open < 0) continue;
    const close = findMatchingBrace(source, open);
    if (close < 0) return null;
    return source.slice(match.index, close + 1);
  }
  return null;
}

function findBodyOpen(source, start) {
  let i = start;
  while (i < source.length) {
    if (source.startsWith("//", i)) {
      const end = source.indexOf("\n", i + 2);
      i = end < 0 ? source.length : end + 1;
      continue;
    }
    if (source.startsWith("/*", i)) {
      i = skipBlockComment(source, i);
      continue;
    }
    const ch = source[i];
    if (ch === "{") return i;
    if (ch === ";") return -1;
    i += 1;
  }
  return -1;
}

function findMatchingBrace(source, open) {
  let depth = 0;
  let i = open;
  while (i < source.length) {
    if (source.startsWith("//", i)) {
      const end = source.indexOf("\n", i + 2);
      i = end < 0 ? source.length : end + 1;
      continue;
    }
    if (source.startsWith("/*", i)) {
      i = skipBlockComment(source, i);
      continue;
    }
    const raw = rawStringEnd(source, i);
    if (raw > i) {
      i = raw;
      continue;
    }
    const ch = source[i];
    if (ch === '"') {
      i = skipQuoted(source, i, '"');
      continue;
    }
    if (ch === "'") {
      if (source[i + 1] === "\\") {
        let j = i + 2;
        while (j < source.length) {
          if (source[j] === "\\") j += 2;
          else if (source[j] === "'") {
            j += 1;
            break;
          } else j += 1;
        }
        i = Math.min(j, source.length);
        continue;
      }
      if (source[i + 2] === "'") {
        i += 3;
        continue;
      }
      // Lifetime such as 'a or 'static, not a char literal.
      i += 1;
      continue;
    }
    if (ch === "{") depth += 1;
    if (ch === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
    i += 1;
  }
  return -1;
}

function skipBlockComment(source, start) {
  let depth = 1;
  let i = start + 2;
  while (i < source.length && depth > 0) {
    if (source.startsWith("/*", i)) {
      depth += 1;
      i += 2;
    } else if (source.startsWith("*/", i)) {
      depth -= 1;
      i += 2;
    } else {
      i += 1;
    }
  }
  return i;
}

function skipQuoted(source, start, quote) {
  let i = start + 1;
  while (i < source.length) {
    if (source[i] === "\\") {
      i += 2;
    } else if (source[i] === quote) {
      return i + 1;
    } else {
      i += 1;
    }
  }
  return source.length;
}

// Matches r"...", r#"..."#, br#"..."#, and cr#"..."# starting at the `r`.
function rawStringEnd(source, start) {
  let i = start;
  if (source[i] === "b" || source[i] === "c") i += 1;
  if (source[i] !== "r") return start;
  // Avoid mistaking an identifier suffix (e.g. `bar`) for a raw string prefix.
  if (start > 0 && /[A-Za-z0-9_]/.test(source[start - 1])) return start;
  let j = i + 1;
  let hashes = 0;
  while (source[j] === "#") {
    hashes += 1;
    j += 1;
  }
  if (source[j] !== '"') return start;
  const closing = `"${"#".repeat(hashes)}`;
  const end = source.indexOf(closing, j + 1);
  return end < 0 ? source.length : end + closing.length;
}
