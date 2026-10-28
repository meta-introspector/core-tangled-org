<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import VouchTab from "#lib/components/profile/tabs/VouchTab.svelte";

	const profile = "did:plc:alice";

	const vouch = (voucher: string, reason: string, createdAt: string) => ({
		actor: profile,
		uri: `at://${voucher}/org.tangled.graph.vouch/${profile}`,
		value: { $type: "org.tangled.graph.vouch", kind: "vouch", reason, createdAt }
	});

	const serviceAuth = (pathname: string): Response =>
		pathname.includes("getServiceAuth")
			? Response.json({ token: "service-auth-jwt" })
			: new Response(null, { status: 404 });

	const installNetwork = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const items = (parameters.vouches as ReturnType<typeof vouch>[] | undefined) ?? [];
		const delay = (parameters.delay as number | undefined) ?? 0;
		const original = window.fetch;
		window.fetch = async (input, init) => {
			const url = input instanceof Request ? input.url : String(input);
			if (url.includes("listNetworkVouches")) {
				await new Promise((resolve) => setTimeout(resolve, delay));
				return Response.json({ items });
			}
			if (url.includes("/xrpc/"))
				return Response.json({ error: "NotFound" }, { status: 404 });
			return original(input, init);
		};
		return () => {
			window.fetch = original;
		};
	};

	const single = [
		vouch(
			"did:plc:bob",
			"Reviewed most of their pull requests on the knot server over the last year. They always follow up on feedback, write clear commit messages and keep their changes small enough to review in one sitting.",
			"2026-09-12T10:00:00.000Z"
		)
	];

	const several = [
		...single,
		vouch("did:plc:charlie", "Great collaborator.", "2026-08-02T10:00:00.000Z"),
		vouch("did:plc:dana", "Helped me set up my first spindle.", "2026-07-20T10:00:00.000Z")
	];

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvasElement" | "canvas">;

	const connector = (canvasElement: HTMLElement) =>
		canvasElement.querySelector<HTMLElement>(".bg-border-default.absolute");

	const noConnector = async ({ canvas, canvasElement }: PlayContext) => {
		await canvas.findByText(/always follow up on feedback/);
		await expect(connector(canvasElement)).toBeNull();
	};

	const withConnector = async ({ canvas, canvasElement }: PlayContext) => {
		await canvas.findByText("Great collaborator.");
		await expect(connector(canvasElement)).not.toBeNull();
	};

	const { Story } = defineMeta({
		title: "Profile/VouchTab",
		component: VouchTab,
		tags: ["autodocs"],
		args: { did: profile, isSelf: true, profileHandle: "alice.tngl.sh" },
		parameters: { auth: { respond: serviceAuth } },
		beforeEach: installNetwork
	});
</script>

<Story name="Single vouch" play={noConnector} parameters={{ vouches: single }} />

<Story name="Several vouches" play={withConnector} parameters={{ vouches: several }} />

<Story
	name="Loading vouches"
	parameters={{ vouches: several, delay: 400 }}
	play={async ({ canvas, canvasElement }) => {
		await expect(canvasElement.querySelector("[aria-hidden=true]")).not.toBeNull();
		await canvas.findByText("Great collaborator.");
	}}
/>
