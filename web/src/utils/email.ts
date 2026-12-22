// Mail clients have different URI limits. This is a soft target: never shorten
// the article title or break the original URL to fit it.
const MAILTO_LIMIT = 2000;

function encodeExcerpt(text: string, budget: number): string {
  let encoded = "";
  let cut = 0;
  // Remember a complete code point boundary for the ellipsis, but use the
  // entire budget if the text fits without truncation.
  for (const char of text) {
    const part = char === "\n" ? "%0D%0A" : encodeURIComponent(char);
    if (encoded.length + part.length > budget) return cut ? encoded.slice(0, cut) + "..." : "";
    encoded += part;
    if (encoded.length + 3 <= budget) cut = encoded.length;
  }
  return encoded;
}

export function buildPostMailto(title: string, url: string, text: string): string {
  const subject = encodeURIComponent(title.replace(/[\r\n]+/g, " "));
  const draft = `mailto:?subject=${subject}&body=${encodeURIComponent(url)}`;
  const separator = url ? "%0D%0A%0D%0A" : "";
  const budget = MAILTO_LIMIT - draft.length - separator.length;
  if (!text || budget <= 0) return draft;

  const excerpt = encodeExcerpt(text.trim(), budget);
  return excerpt ? draft + separator + excerpt : draft;
}
