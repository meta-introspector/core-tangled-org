// the extensions appview/pages/markup/format.go treats as markdown
const MARKDOWN = /\.(md|markdown|mdown|mkdn|mkd)$/i;

export const isMarkdownFile = (filename: string): boolean => MARKDOWN.test(filename);
