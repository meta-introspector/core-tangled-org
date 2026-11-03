import { labelDefinitionUri } from "#lib/api/labels.ts";

export const ticketPreviewPage = {
	sveltekit_experimental: {
		state: { page: { data: { publicConfig: { bobbinUrl: "https://bobbin.example.test" } } } }
	}
};

export const ticketPreview = (url: URL) => {
	if (url.pathname.endsWith("org.tangled.track.getTicketView")) {
		return Response.json({
			uri: url.searchParams.get("uri"),
			title: { $type: "org.tangled.markup.markdown#inline", text: "" },
			body: {
				$type: "org.tangled.markup.markdown",
				text: "Reconnecting to the spindle drops every log line buffered while the socket was down, so the run view shows a gap until the next step starts.\n\nRepro: kill the connection mid-step and reload."
			},
			state: "open",
			tangledLabels: [{ key: "bug" }, { key: "spindle" }],
			createdAt: "2026-10-12T09:30:00.000Z"
		});
	}
	if (url.pathname.endsWith("org.tangled.label.listDefinitions")) {
		const subject = url.searchParams.get("subject") ?? "";
		return Response.json({
			items: [
				{ key: "bug", name: "bug", color: "#dc2626" },
				{ key: "spindle", name: "spindle", color: "#2563eb" }
			].map(({ key, name, color }) => ({
				uri: labelDefinitionUri(subject, key),
				value: { name, color, createdAt: "2026-01-01T00:00:00.000Z" }
			}))
		});
	}
};
