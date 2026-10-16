import { describe, expect, it, vi } from "vitest";
import { render } from "svelte/server";
import type { ListEmailItem } from "#lib/api/emails.ts";
import {
	announceEmailVerified,
	recheckUnverifiedEmails,
	type EmailVerificationChannel,
	type Visibility
} from "#lib/components/settings/tabs/emailRecheck.ts";
import EmailsTab from "#lib/components/settings/tabs/EmailsTab.svelte";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";

const email = (address: string, verified: boolean, primary = false): ListEmailItem => ({
	address,
	verified,
	primary,
	createdAt: "2026-09-17T00:00:00Z"
});

const settled = async () => {
	await Promise.resolve();
	await Promise.resolve();
	await Promise.resolve();
};

const fakeVisibility = (hidden = false) => {
	let onVisible: () => void = () => {};
	let onFocus: () => void = () => {};
	const visibility: Visibility = {
		isHidden: () => hidden,
		subscribe: (v, f) => {
			onVisible = v;
			onFocus = f;
			return () => {};
		}
	};
	return { visibility, visible: () => onVisible(), focus: () => onFocus() };
};

const fakeChannel = () => {
	let onVerified: () => void = () => {};
	let unsubscribed = false;
	const channel: EmailVerificationChannel = {
		announce: () => {},
		subscribe: (handler) => {
			onVerified = handler;
			return () => {
				unsubscribed = true;
			};
		}
	};
	return { channel, verifiedElsewhere: () => onVerified(), wasUnsubscribed: () => unsubscribed };
};

describe("recheckUnverifiedEmails", () => {
	it("refetches when the tab becomes visible", async () => {
		const { visibility, visible } = fakeVisibility();
		const { channel } = fakeChannel();
		const initial = [email("alice@example.com", false)];
		const fetchLatest = vi.fn().mockResolvedValue(initial);
		const stop = recheckUnverifiedEmails(
			() => initial,
			fetchLatest,
			() => {},
			{ visibility, channel }
		);

		expect(fetchLatest).not.toHaveBeenCalled();
		visible();
		await settled();
		expect(fetchLatest).toHaveBeenCalledOnce();
		stop();
	});

	it("refetches on window focus", async () => {
		const { visibility, focus } = fakeVisibility();
		const { channel } = fakeChannel();
		const initial = [email("alice@example.com", false)];
		const fetchLatest = vi.fn().mockResolvedValue(initial);
		const stop = recheckUnverifiedEmails(
			() => initial,
			fetchLatest,
			() => {},
			{ visibility, channel }
		);

		focus();
		await settled();
		expect(fetchLatest).toHaveBeenCalledOnce();
		stop();
	});

	it("refetches when another tab reports a verification", async () => {
		const { visibility } = fakeVisibility();
		const { channel, verifiedElsewhere } = fakeChannel();
		const unverified = [email("alice@example.com", false)];
		const verified = [email("alice@example.com", true)];
		const fetchLatest = vi.fn().mockResolvedValue(verified);
		let current = unverified;
		const stop = recheckUnverifiedEmails(
			() => current,
			fetchLatest,
			(updated) => {
				current = updated;
			},
			{ visibility, channel }
		);

		verifiedElsewhere();
		await settled();
		expect(fetchLatest).toHaveBeenCalledOnce();
		expect(current[0].verified).toBe(true);
		stop();
	});

	it("ignores triggers while the tab is hidden", async () => {
		const { visibility, visible } = fakeVisibility(true);
		const { channel } = fakeChannel();
		const initial = [email("alice@example.com", false)];
		const fetchLatest = vi.fn().mockResolvedValue(initial);
		const stop = recheckUnverifiedEmails(
			() => initial,
			fetchLatest,
			() => {},
			{ visibility, channel }
		);

		visible();
		await settled();
		expect(fetchLatest).not.toHaveBeenCalled();
		stop();
	});

	it("runs once more when a trigger lands during an in-flight fetch", async () => {
		const { visibility, visible } = fakeVisibility();
		const { channel } = fakeChannel();
		const initial = [email("alice@example.com", false)];
		let release: (rows: ListEmailItem[]) => void = () => {};
		const fetchLatest = vi.fn(
			() =>
				new Promise<ListEmailItem[]>((resolve) => {
					release = resolve;
				})
		);
		const stop = recheckUnverifiedEmails(
			() => initial,
			fetchLatest,
			() => {},
			{ visibility, channel }
		);

		visible();
		await settled();
		expect(fetchLatest).toHaveBeenCalledOnce();

		visible();
		await settled();
		expect(fetchLatest).toHaveBeenCalledOnce();

		release(initial);
		await settled();
		expect(fetchLatest).toHaveBeenCalledTimes(2);
		stop();
	});

	it("stops refetching and unsubscribes once torn down", async () => {
		const { visibility, visible } = fakeVisibility();
		const { channel, verifiedElsewhere, wasUnsubscribed } = fakeChannel();
		const initial = [email("alice@example.com", false)];
		const fetchLatest = vi.fn().mockResolvedValue(initial);
		const stop = recheckUnverifiedEmails(
			() => initial,
			fetchLatest,
			() => {},
			{ visibility, channel }
		);

		stop();
		expect(wasUnsubscribed()).toBe(true);

		visible();
		verifiedElsewhere();
		await settled();
		expect(fetchLatest).not.toHaveBeenCalled();
	});

	it("does nothing when every row is already verified", async () => {
		const { visibility, visible } = fakeVisibility();
		const { channel } = fakeChannel();
		const verified = [email("alice@example.com", true)];
		const fetchLatest = vi.fn().mockResolvedValue(verified);
		const stop = recheckUnverifiedEmails(
			() => verified,
			fetchLatest,
			() => {},
			{ visibility, channel }
		);

		visible();
		await settled();
		expect(fetchLatest).not.toHaveBeenCalled();
		stop();
	});
});

describe("announceEmailVerified", () => {
	it("is a no-op without a document, so the server render cannot throw", () => {
		expect(() => announceEmailVerified("alice@example.com")).not.toThrow();
	});
});

describe("EmailsTab rows", () => {
	const mockAuth = (): Map<unknown, Auth> =>
		new Map([
			[
				AUTH_KEY,
				{
					agent: {
						session: { token: { sub: "did:plc:alice" } }
					} as unknown as OAuthUserAgent,
					currentDid: "did:plc:alice",
					agentPending: false
				} as unknown as Auth
			]
		]);

	it("renders the verified row with the actions that row supports", () => {
		const unverifiedHtml = render(EmailsTab, {
			props: { initialEmails: [email("alice@example.com", false)] },
			context: mockAuth()
		}).body;
		expect(unverifiedHtml).toContain("Unverified");
		expect(unverifiedHtml).toContain("Resend link");
		expect(unverifiedHtml).not.toContain("Set as primary");

		const verifiedHtml = render(EmailsTab, {
			props: { initialEmails: [email("alice@example.com", true)] },
			context: mockAuth()
		}).body;
		expect(verifiedHtml).toContain("Verified");
		expect(verifiedHtml).toContain("Set as primary");
		expect(verifiedHtml).not.toContain("Unverified");
	});
});
