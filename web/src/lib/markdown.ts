/** Markdown → HTML for the transcript.
 *
 * The source is agent output, so `inline` escapes every fragment before it
 * writes HTML, and only the tags this module emits reach the page: headings,
 * paragraphs, lists, quotes, rules, pipe tables, fenced code, and inline
 * code/bold/italic/links. Link targets keep their scheme checked, because
 * `javascript:` in an `href` is a script tag with extra steps.
 */

/** The subset of Markdown the transcript renders. */
export function renderMarkdown(source: string): string {
  // Block syntax is read from the raw text; `inline` escapes every fragment
  // before it becomes HTML.
  const lines = source.replaceAll("\r\n", "\n").split("\n");
  const at = (index: number): string => lines[index] ?? "";
  const html: string[] = [];
  let index = 0;

  const takeWhile = (matches: (line: string) => boolean): string[] => {
    const taken: string[] = [];
    while (index < lines.length && matches(at(index))) {
      taken.push(at(index));
      index += 1;
    }
    return taken;
  };

  while (index < lines.length) {
    const line = at(index);

    if (line.trim().startsWith("```")) {
      const fence = line.trim().slice(3).trim();
      index += 1;
      const body = takeWhile((next) => !next.trim().startsWith("```"));
      index += 1;
      const language = /^[\w.+#-]+$/.test(fence) ? ` data-language="${fence}"` : "";
      html.push(
        `<pre class="log md-code"${language}><code>${escapeHtml(body.join("\n"))}</code></pre>`,
      );
      continue;
    }

    if (line.trim() === "") {
      index += 1;
      continue;
    }

    const heading = /^(#{1,6})\s+(.*)$/.exec(line.trim());
    if (heading !== null) {
      // Below the conversation's own heading, never competing with it.
      const level = Math.min(6, (heading[1] ?? "").length + 2);
      html.push(`<h${level} class="md-heading">${inline(heading[2] ?? "")}</h${level}>`);
      index += 1;
      continue;
    }

    if (/^(\*{3,}|-{3,}|_{3,})$/.test(line.trim())) {
      html.push(`<hr class="md-rule" />`);
      index += 1;
      continue;
    }

    if (/^\s*>\s?/.test(line)) {
      const quoted = takeWhile((next) => /^\s*>\s?/.test(next)).map((next) =>
        next.replace(/^\s*>\s?/, ""),
      );
      html.push(`<blockquote class="md-quote">${renderMarkdown(quoted.join("\n"))}</blockquote>`);
      continue;
    }

    if (/^\s*[-*+]\s+/.test(line)) {
      const items = takeWhile((next) => /^\s*[-*+]\s+/.test(next)).map((next) =>
        next.replace(/^\s*[-*+]\s+/, ""),
      );
      html.push(`<ul class="md-list">${items.map((item) => `<li>${inline(item)}</li>`).join("")}</ul>`);
      continue;
    }

    if (/^\s*\d+[.)]\s+/.test(line)) {
      const items = takeWhile((next) => /^\s*\d+[.)]\s+/.test(next)).map((next) =>
        next.replace(/^\s*\d+[.)]\s+/, ""),
      );
      html.push(`<ol class="md-list">${items.map((item) => `<li>${inline(item)}</li>`).join("")}</ol>`);
      continue;
    }

    const table = pipeTable(lines, index);
    if (table !== null) {
      html.push(table.html);
      index = table.next;
      continue;
    }

    const paragraph = takeWhile(
      (next) =>
        next.trim() !== "" &&
        !next.trim().startsWith("```") &&
        !/^(#{1,6})\s+/.test(next.trim()) &&
        !/^\s*([-*+]|\d+[.)])\s+/.test(next) &&
        !/^\s*>\s?/.test(next),
    );
    html.push(
      `<p class="md-paragraph">${inline(paragraph.join("\n")).replaceAll("\n", "<br />")}</p>`,
    );
  }

  return html.join("");
}

/** `| a | b |` then `|---|---|`, then the body rows. */
function pipeTable(lines: string[], start: number): { html: string; next: number } | null {
  const header = lines[start] ?? "";
  const rule = lines[start + 1] ?? "";
  if (!header.includes("|") || !/^\s*\|?[\s:|-]+\|[\s:|-]*$/.test(rule)) {
    return null;
  }
  const cells = (line: string): string[] =>
    line
      .trim()
      .replace(/^\|/, "")
      .replace(/\|$/, "")
      .split("|")
      .map((cell) => cell.trim());
  const head = cells(header);
  if (head.length !== cells(rule).length) return null;

  const rows: string[][] = [];
  let index = start + 2;
  while ((lines[index] ?? "").includes("|") && (lines[index] ?? "").trim() !== "") {
    rows.push(cells(lines[index] ?? ""));
    index += 1;
  }
  const html = [
    `<div class="table-wrap md-table"><table class="table">`,
    `<thead><tr>${head.map((cell) => `<th>${inline(cell)}</th>`).join("")}</tr></thead>`,
    `<tbody>${rows
      .map((row) => `<tr>${row.map((cell) => `<td>${inline(cell)}</td>`).join("")}</tr>`)
      .join("")}</tbody>`,
    `</table></div>`,
  ].join("");
  return { html, next: index };
}

function inline(text: string): string {
  // Code spans first: their content must survive every other rule untouched.
  const spans: string[] = [];
  let out = escapeHtml(text).replace(/`([^`]+)`/g, (_match, code: string) => {
    spans.push(code);
    return `\u0000${spans.length - 1}\u0000`;
  });
  out = out.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (match, label: string, href: string) =>
    safeHref(href) === null
      ? match
      : `<a class="link-inline" href="${href}" target="_blank" rel="noreferrer">${label}</a>`,
  );
  out = out.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  out = out.replace(/(^|[\s(])\*([^*\n]+)\*/g, "$1<em>$2</em>");
  out = out.replace(/(^|[\s(])_([^_\n]+)_/g, "$1<em>$2</em>");
  out = out.replace(/~~([^~]+)~~/g, "<del>$1</del>");
  return out.replace(/\u0000(\d+)\u0000/g, (_match, index: string) => {
    return `<code class="code">${spans[Number(index)] ?? ""}</code>`;
  });
}

/** Only these schemes become links; anything else stays as written text. */
export function safeHref(href: string): string | null {
  return /^(https?:\/\/|mailto:)/i.test(href) ? href : null;
}

function escapeHtml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}
