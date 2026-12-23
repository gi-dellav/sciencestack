import { describe, expect, test } from "bun:test";
import { renderMarkdown, safeHref } from "./markdown";

describe("renderMarkdown", () => {
  test("wraps prose in paragraphs and keeps line breaks", () => {
    expect(renderMarkdown("one\ntwo\n\nthree")).toBe(
      '<p class="md-paragraph">one<br />two</p><p class="md-paragraph">three</p>',
    );
  });

  test("renders headings below the page outline", () => {
    expect(renderMarkdown("# Results")).toBe('<h3 class="md-heading">Results</h3>');
    expect(renderMarkdown("#### Deep")).toBe('<h6 class="md-heading">Deep</h6>');
  });

  test("renders fenced code without touching its content", () => {
    const html = renderMarkdown("```python\nx = 1 < 2 and **not bold**\n```");
    expect(html).toBe(
      '<pre class="log md-code" data-language="python"><code>x = 1 &lt; 2 and **not bold**</code></pre>',
    );
  });

  test("renders lists, quotes and rules", () => {
    expect(renderMarkdown("- a\n- b")).toBe('<ul class="md-list"><li>a</li><li>b</li></ul>');
    expect(renderMarkdown("1. a\n2. b")).toBe('<ol class="md-list"><li>a</li><li>b</li></ol>');
    expect(renderMarkdown("> quoted")).toContain('<blockquote class="md-quote">');
    expect(renderMarkdown("---")).toBe('<hr class="md-rule" />');
  });

  test("renders inline code, weights and strikethrough", () => {
    expect(renderMarkdown("use `pd.read_csv` here")).toBe(
      '<p class="md-paragraph">use <code class="code">pd.read_csv</code> here</p>',
    );
    expect(renderMarkdown("**bold** and *soft* and ~~gone~~")).toBe(
      '<p class="md-paragraph"><strong>bold</strong> and <em>soft</em> and <del>gone</del></p>',
    );
  });

  test("keeps underscores inside identifiers", () => {
    const html = renderMarkdown("call read_csv_file now");
    expect(html).not.toContain("<em>");
  });

  test("renders a pipe table", () => {
    const html = renderMarkdown("| gene | padj |\n|---|---|\n| TP53 | 0.01 |\n");
    expect(html).toContain("<th>gene</th><th>padj</th>");
    expect(html).toContain("<td>TP53</td><td>0.01</td>");
    expect(html).not.toContain("md-paragraph");
  });

  test("escapes html so agent output cannot inject markup", () => {
    const html = renderMarkdown('<img src=x onerror="alert(1)"> & <script>');
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<script");
    expect(html).toContain("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;");
  });

  test("links only safe schemes", () => {
    expect(renderMarkdown("[docs](https://example.org/a)")).toContain(
      '<a class="link-inline" href="https://example.org/a" target="_blank" rel="noreferrer">docs</a>',
    );
    const hostile = renderMarkdown("[click](javascript:alert(1))");
    expect(hostile).not.toContain("<a ");
    expect(hostile).toContain("javascript:alert(1)");
  });
});

describe("safeHref", () => {
  test("accepts web and mail schemes only", () => {
    expect(safeHref("https://example.org")).toBe("https://example.org");
    expect(safeHref("mailto:sci@example.org")).toBe("mailto:sci@example.org");
    expect(safeHref("javascript:alert(1)")).toBeNull();
    expect(safeHref("data:text/html,<b>")).toBeNull();
    expect(safeHref("/local/path")).toBeNull();
  });
});
