// Draws each Mermaid block of the page, as GitHub does for the same Markdown. Without
// scripts the block stays readable as text.
for (const code of document.querySelectorAll('code[data-lang="mermaid"]')) {
  const diagram = document.createElement('div');
  diagram.className = 'mermaid';
  diagram.textContent = code.textContent;
  code.parentElement.replaceWith(diagram);
}
mermaid.initialize({
  startOnLoad: false,
  theme: matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'neutral',
});
mermaid.run();
