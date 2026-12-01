const mount = '/app/';

export function mountShell(html: string): string {
  return new HTMLRewriter()
    .on('base, script[data-exact-scheme], link[rel="manifest"]', { element: element => element.remove() })
    .on('[src], [href], [poster]', {
      element(element) {
        for (const name of ['src', 'href', 'poster']) {
          const value = element.getAttribute(name);
          if (value?.startsWith('./')) element.setAttribute(name, mount + value.slice(2));
        }
      },
    })
    .on('style', {
      text(text) {
        const rewritten = text.text.replace(/url\(\s*(["']?)\.\//g, "url($1" + mount);
        if (rewritten !== text.text) text.replace(rewritten, { html: true });
      },
    })
    .transform(html);
}
