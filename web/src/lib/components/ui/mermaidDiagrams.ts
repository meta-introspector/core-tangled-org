import type { Mounted } from "pele/lazy";
import type { Action } from "svelte/action";

type Diagram = { pre: HTMLElement; host: HTMLElement; line?: string; mounted: Mounted };

export const mermaidDiagrams: Action<HTMLElement, unknown> = (node) => {
	let diagrams: Diagram[] = [];
	let pass = 0;

	const clear = () => {
		pass++;
		for (const { pre, host, line, mounted } of diagrams) {
			mounted.destroy();
			host.remove();
			pre.hidden = false;
			if (line !== undefined) pre.dataset.line = line;
		}
		diagrams = [];
	};

	const show = async (pre: HTMLElement, current: number) => {
		const source = pre.textContent ?? "";
		const pele = await import("pele/lazy");
		if (!(await pele.load(pele.detectType(source))) || current !== pass) return;

		const host = document.createElement("div");
		host.dataset.mermaid = "";
		pre.after(host);
		const mounted = pele.mount(host, source, { linkRel: "nofollow noopener noreferrer" });
		if (!mounted.result) {
			mounted.destroy();
			host.remove();
			return;
		}

		const line = pre.dataset.line;
		if (line !== undefined) {
			host.dataset.line = line;
			delete pre.dataset.line;
		}
		pre.hidden = true;
		diagrams.push({ pre, host, line, mounted });
	};

	const run = () => {
		clear();
		const current = pass;
		for (const pre of node.querySelectorAll<HTMLElement>("pre.mermaid"))
			void show(pre, current).catch(() => {});
	};

	run();
	return { update: run, destroy: clear };
};
