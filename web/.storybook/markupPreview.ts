const ENDPOINT = "/_internal/markup";

const escape = (text: string): string =>
	text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

const render = (source: string, sourceLines: boolean): string => {
	const blocks: string[] = [];
	let start = 0;
	let lines: string[] = [];
	const flush = () => {
		if (lines.length === 0) return;
		const attr = sourceLines ? ` data-line="${start}"` : "";
		const first = lines[0];
		const heading = /^(#{1,6}) (.*)$/.exec(first);
		blocks.push(
			heading
				? `<h${heading[1].length}${attr}>${escape(heading[2])}</h${heading[1].length}>`
				: `<p${attr}>${escape(lines.join(" "))}</p>`
		);
		lines = [];
	};
	source.split("\n").forEach((line, index) => {
		if (line.trim() === "") return flush();
		if (lines.length === 0) start = index;
		lines.push(line);
		if (/^#{1,6} /.test(line)) flush();
	});
	flush();
	return `<div data-markup>${blocks.join("\n")}</div>`;
};

export const stubMarkupEndpoint = (): void => {
	const original = window.fetch;
	window.fetch = async (input, init) => {
		const href = input instanceof Request ? input.url : String(input);
		if (new URL(href, location.href).pathname !== ENDPOINT) return original(input, init);
		const { contents, sourceLines } = JSON.parse(String(init?.body));
		return Response.json({ html: render(contents, sourceLines === true) });
	};
};
