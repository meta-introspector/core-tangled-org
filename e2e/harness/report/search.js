// inlined at the end of the report so the elements exist before it looks them up
const input = document.getElementById("search");
const count = document.getElementById("search-count");
const show = document.getElementById("show");
const flows = [...document.querySelectorAll("[data-search]")];
const folds = [...document.querySelectorAll("[data-fold], [data-search]")];
const total = new Set(flows.map((flow) => flow.dataset.key)).size;
for (const fold of folds) fold.dataset.drawn = fold.open ? "open" : "";

// search ignores the show filter, which comes back once the box is empty
let filtered;
const apply = () => {
	const query = input.value.trim().toLowerCase();
	if (query && filtered === undefined) {
		filtered = show.value;
		show.value = "all";
	} else if (!query && filtered !== undefined) {
		show.value = filtered;
		filtered = undefined;
	}
	pressed();
	for (const flow of flows) flow.hidden = query !== "" && !textOf(flow).includes(query);
	const found = flows.filter((flow) => !flow.hidden);
	// flows repeat once per failure, so count unique keys
	const matches = new Set(found.map((flow) => flow.dataset.key)).size;
	for (const fold of folds) {
		// only open found flows when there are five or fewer, or the page becomes a wall of cards
		const wanted = fold.matches("[data-search]")
			? matches <= 5
			: found.some((flow) => fold.contains(flow));
		fold.open = query ? wanted : fold.dataset.drawn === "open";
	}
	for (const section of document.querySelectorAll("[data-section]"))
		section.hidden = query !== "" && !section.querySelector("[data-search]:not([hidden])");
	for (const group of document.querySelectorAll("[data-group]")) {
		const shown = group.querySelectorAll("[data-search]:not([hidden])").length;
		group.hidden = query !== "" && shown === 0;
		const label = group.querySelector("[data-count]");
		if (label)
			label.textContent = query
				? `${shown} of ${label.dataset.count} flows`
				: `${label.dataset.count} flows`;
	}
	const visible = new Set(
		found.filter((flow) => flow.checkVisibility()).map((flow) => flow.dataset.key)
	);
	count.textContent = query ? `${visible.size} of ${total} match` : "";
	document.getElementById("search-empty").hidden = !query || visible.size > 0;
	reveal(query ? found.filter((flow) => flow.open && flow.checkVisibility()) : [], query);
};

// raw bodies can be huge, so this only gets built once a search starts
const index = new Map();
const textOf = (flow) => {
	if (!index.has(flow)) {
		const raws = [...flow.querySelectorAll("[data-raw]")].map((pre) => JSON.parse(pre.dataset.raw));
		index.set(flow, [flow.dataset.search, flow.textContent, ...raws].join("\n").toLowerCase());
	}
	return index.get(flow);
};

const places = [
	["[data-body]", "body"],
	["[data-request] pre", "header"],
	["pre", "error"],
	["[data-request] > summary, [data-request] .break-all", "url"],
	["dl", "step facts"],
	["[data-search] > summary", "flow title"],
	["summary", "step title"]
];
let opened = [];

// the walker only sees text that is drawn, so json bodies get grown first
const reveal = (shown, query) => {
	for (const fold of opened) fold.open = false;
	opened = [];
	const ranges = [];
	for (const flow of shown) {
		const hits = new Set();
		for (const body of flow.querySelectorAll("[data-body]")) {
			if (!body.querySelector("[data-pretty]").textContent.toLowerCase().includes(query)) continue;
			drawBody(body);
			growAll(body.querySelector("[data-tree]"));
		}
		const walker = document.createTreeWalker(flow, NodeFilter.SHOW_TEXT);
		for (let text = walker.nextNode(); text; text = walker.nextNode()) {
			const lower = text.data.toLowerCase();
			const parent = text.parentElement;
			if (!lower.includes(query) || parent.closest("[data-hit]")) continue;
			const tail = parent.closest("[data-tail]");
			if (tail) {
				tail.hidden = false;
				tail.nextElementSibling?.remove();
			}
			if (parent.closest("[hidden]")) continue;
			for (let at = lower.indexOf(query); at >= 0; at = lower.indexOf(query, at + query.length)) {
				const range = new Range();
				range.setStart(text, at);
				range.setEnd(text, at + query.length);
				ranges.push(range);
			}
			for (let fold = parent.closest("details"); fold && fold !== flow;) {
				if (!fold.open) {
					fold.open = true;
					opened.push(fold);
				}
				fold = fold.parentElement.closest("details");
			}
			const place = places.find(([selector]) => parent.closest(selector));
			hits.add(place && flow.contains(parent.closest(place[0])) ? place[1] : "flow");
		}
		const hint = flow.querySelector("[data-hit]");
		hint.textContent = hits.size ? `matched in ${[...hits].join(", ")}` : "";
		hint.hidden = !hits.size;
	}
	for (const hint of document.querySelectorAll("[data-hit]"))
		if (!shown.some((flow) => flow.contains(hint))) hint.hidden = true;
	if (window.CSS?.highlights) CSS.highlights.set("search", new Highlight(...ranges));
};

// clipboard api is refused on file:// pages, so fall back to a hidden textarea
const copy = async (text) => {
	try {
		await navigator.clipboard.writeText(text);
		return;
	} catch {
		const area = document.createElement("textarea");
		area.value = text;
		area.style.cssText = "position:fixed;opacity:0";
		document.body.append(area);
		area.select();
		document.execCommand("copy");
		area.remove();
	}
};

const copied = (element) => {
	element.dataset.copied = "";
	clearTimeout(element.copyTimer);
	element.copyTimer = setTimeout(() => delete element.dataset.copied, 1200);
};

document.addEventListener("click", (event) => {
	const target = event.target.closest?.("[data-loc], [data-copy], [data-copy-all]");
	if (!target) return;
	event.preventDefault();
	const text = target.hasAttribute("data-copy-all")
		? [...target.parentElement.nextElementSibling.querySelectorAll("[data-copy]")]
				.map((button) => button.dataset.copy)
				.join("\n\n")
		: (target.dataset.copy ?? (event.shiftKey ? target.dataset.abs : target.dataset.loc));
	copy(text).then(() => copied(target));
});

const caret = document.getElementById("json-caret").content.firstElementChild;
const tools = document.getElementById("body-tools").content.firstElementChild;
const STRING_CAP = 300;
const FOLD_FROM = 2;

const element = (tag, className, text) => {
	const node = document.createElement(tag);
	if (className) node.className = className;
	if (text !== undefined) node.textContent = text;
	return node;
};

const rawOf = (body) => {
	const pretty = body.querySelector("[data-pretty]");
	if (pretty.dataset.raw) return JSON.parse(pretty.dataset.raw);
	try {
		return JSON.stringify(JSON.parse(pretty.textContent));
	} catch {
		return pretty.textContent;
	}
};

const leaf = (value) => {
	if (value === null) return element("span", "nul", "null");
	if (typeof value === "number") return element("span", "num", String(value));
	if (typeof value === "boolean") return element("span", "bool", String(value));
	const text = JSON.stringify(value);
	const span = element("span", "str", text.slice(0, STRING_CAP));
	if (text.length > STRING_CAP) {
		const tail = element("span", "", text.slice(STRING_CAP));
		tail.hidden = true;
		tail.dataset.tail = "";
		const more = element("button", "more", `show all, ${text.length - STRING_CAP} more`);
		more.type = "button";
		more.dataset.more = "";
		span.append(tail, more);
	}
	return span;
};

const preview = (value) => {
	const brief = (item) =>
		item !== null && typeof item === "object"
			? Array.isArray(item)
				? "[…]"
				: "{…}"
			: typeof item === "string"
				? JSON.stringify(item.length > 24 ? `${item.slice(0, 24)}…` : item)
				: String(item);
	const entries = Array.isArray(value)
		? value.slice(0, 4).map(brief)
		: Object.entries(value)
				.slice(0, 4)
				.map(([key, item]) => `${key}: ${brief(item)}`);
	const more = Object.keys(value).length > 4 ? ", …" : "";
	return Array.isArray(value) ? `[${entries.join(", ")}${more}]` : `{${entries.join(", ")}${more}}`;
};

const row = (key, tag = "div") => {
	const line = element(tag, "row");
	if (key !== undefined) line.append(element("span", "key", key));
	return line;
};

const node = (key, value, depth) => {
	if (value === null || typeof value !== "object") {
		const line = row(key);
		line.prepend(element("span", "leaf"));
		line.append(leaf(value));
		return line;
	}
	const count = Object.keys(value).length;
	const fold = element("details");
	const summary = row(key, "summary");
	summary.prepend(caret.cloneNode(true));
	const peek = element("span", "", preview(value));
	peek.dataset.preview = "";
	summary.append(
		element("span", "punct", Array.isArray(value) ? `[ ${count} ]` : `{ ${count} }`),
		peek
	);
	fold.append(summary);
	fold.json = value;
	fold.depth = depth;
	if (depth < FOLD_FROM) grow(fold);
	return fold;
};

const grow = (fold) => {
	if (fold.grown) return;
	fold.grown = true;
	fold.open = true;
	const kids = element("div", "kids");
	for (const [key, value] of Object.entries(fold.json))
		kids.append(node(key, value, fold.depth + 1));
	fold.append(kids);
};

const growAll = (tree) => {
	let closed;
	while ((closed = [...tree.querySelectorAll("details")].filter((fold) => !fold.grown)).length)
		for (const fold of closed) grow(fold);
};

const drawBody = (body) => {
	if (body.drawn) return;
	body.drawn = true;
	body.querySelector("[data-body-tools]").replaceWith(tools.cloneNode(true));
	const pretty = body.querySelector("[data-pretty]");
	let value;
	try {
		value = JSON.parse(pretty.textContent);
	} catch {
		body.querySelector("[data-json-only]").hidden = true;
		return;
	}
	const tree = body.querySelector("[data-tree]");
	const top = node(undefined, value, 0);
	tree.append(top);
	body.querySelector("[data-raw-view]").textContent = rawOf(body);
	pretty.hidden = true;
	tree.hidden = false;
};

const drawIn = (scope) => {
	for (const body of scope.querySelectorAll("[data-body]")) drawBody(body);
};

const view = (body, which) => {
	body.querySelector("[data-tree]").hidden = which !== "tree";
	body.querySelector("[data-raw-view]").hidden = which !== "raw";
	for (const button of body.querySelectorAll("[data-view]"))
		button.setAttribute("aria-pressed", String(button.dataset.view === which));
};

document.addEventListener(
	"toggle",
	(event) => {
		const target = event.target;
		if (!target.open) return;
		if (target.matches("[data-request]")) drawIn(target);
		else if (target.closest("[data-tree]") && target.json) grow(target);
	},
	true
);
for (const request of document.querySelectorAll("[data-request][open]")) drawIn(request);

document.addEventListener("click", (event) => {
	const target = event.target.closest?.(
		"[data-view], [data-unfold], [data-fold-all], [data-copy-body], [data-more]"
	);
	if (!target) return;
	event.preventDefault();
	const body = target.closest("[data-body]");
	if (target.dataset.view) view(body, target.dataset.view);
	else if (target.hasAttribute("data-unfold")) {
		view(body, "tree");
		growAll(body.querySelector("[data-tree]"));
		for (const fold of body.querySelectorAll("[data-tree] details")) fold.open = true;
	} else if (target.hasAttribute("data-fold-all")) {
		view(body, "tree");
		for (const fold of body.querySelectorAll("[data-tree] details")) fold.open = false;
		body.querySelector("[data-tree] details").open = true;
	} else if (target.hasAttribute("data-more")) {
		target.previousElementSibling.hidden = false;
		target.remove();
	} else copy(rawOf(body)).then(() => copied(target));
});

// editors open a dropped file:// uri, text/plain carries the line for the ones that read it
document.addEventListener("dragstart", (event) => {
	const target = event.target.closest?.("[data-loc]");
	if (!target) return;
	const [file] = target.dataset.abs.split(/:(?=\d+$)/);
	event.dataTransfer.setData("text/uri-list", `file://${file}`);
	event.dataTransfer.setData("text/plain", target.dataset.abs);
});

for (const button of document.querySelectorAll("[data-copy], [data-copy-all]"))
	button.hidden = false;

document.getElementById("search-box").classList.replace("hidden", "flex");
const pressed = () => {
	for (const button of document.querySelectorAll("[data-show]"))
		button.setAttribute("aria-pressed", String(button.dataset.show === show.value));
};
document.addEventListener("click", (event) => {
	const target = event.target.closest?.("[data-show]");
	if (!target) return;
	show.value = target.dataset.show;
	show.dispatchEvent(new Event("change"));
});
pressed();
let typing;
input.addEventListener("input", () => {
	clearTimeout(typing);
	typing = setTimeout(apply, 120);
});
show.addEventListener("change", () => {
	filtered = undefined;
	apply();
});
document.addEventListener("keydown", (event) => {
	if (event.key === "/" && document.activeElement !== input) {
		event.preventDefault();
		input.focus();
	} else if (event.key === "Escape" && document.activeElement === input) {
		input.value = "";
		apply();
		input.blur();
	}
});
