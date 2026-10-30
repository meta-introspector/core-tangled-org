const MARKDOWN = /\.(md|markdown|mdown|mkdn|mkd)$/i;

export const isMarkdownFile = (filename: string): boolean => MARKDOWN.test(filename);
