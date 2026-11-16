import { mount, unmount } from "svelte";
import type { Action } from "svelte/action";
import type { TicketRefView } from "#lib/api/ticketRef.ts";
import TicketRefChip from "#lib/components/repo/tickets/TicketRefChip.svelte";
import { parseTicketUrl, ticketRefPath, type TicketRefTarget } from "#lib/markup/ticketRef.ts";

const views = new Map<string, Promise<TicketRefView | null>>();

const endpoint = ({ owner, repo, rkey }: TicketRefTarget): string =>
	`/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/ticket-ref/${rkey}`;

export const loadTicketRefView = (target: TicketRefTarget): Promise<TicketRefView | null> => {
	const url = endpoint(target);
	let view = views.get(url);
	if (!view) {
		view = fetch(url).then(
			(response) => (response.ok ? (response.json() as Promise<TicketRefView>) : null),
			() => null
		);
		views.set(url, view);
		void view.then((resolved) => {
			if (!resolved) views.delete(url);
		});
	}
	return view;
};

export const ticketRefs: Action<HTMLElement, unknown> = (node) => {
	let mounted: ReturnType<typeof mount>[] = [];
	let generation = 0;

	const clear = () => {
		for (const component of mounted) void unmount(component);
		mounted = [];
	};

	const run = () => {
		clear();
		const current = ++generation;
		for (const anchor of node.querySelectorAll<HTMLAnchorElement>("a.ticket-ref")) {
			const target = parseTicketUrl(anchor.href, location.host);
			if (!target) continue;
			const label = anchor.textContent ?? "";
			void loadTicketRefView(target).then((ref) => {
				if (!ref || current !== generation || !anchor.isConnected) return;
				const slot = document.createElement("span");
				anchor.replaceWith(slot);
				mounted.push(
					mount(TicketRefChip, {
						target: slot,
						props: { ref, href: ticketRefPath(target), label }
					})
				);
			});
		}
	};

	run();
	return {
		update: run,
		destroy: () => {
			generation++;
			clear();
		}
	};
};
