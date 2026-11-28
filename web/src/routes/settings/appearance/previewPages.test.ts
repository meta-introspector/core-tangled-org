import { expect, it } from "vitest";
import { previewDestination } from "#routes/settings/appearance/previewPages.ts";

it("keeps navigation within the sample pages", () => {
	const origin = "https://tangled.test";
	const to = (href: string) => previewDestination(href, origin);
	expect(to("/timeline")).toBe("dashboard");
	expect(to("/garden.example/")).toBe("profile");
	expect(to("/garden.example?tab=followers")).toBeUndefined();
	expect(to("/moss.example")).toBeUndefined();
	expect(to("//elsewhere.test/garden.example")).toBeUndefined();
	expect(to("/garden.example/hello/")).toBe("repository");
	expect(to(`${origin}/garden.example/hello/issues/42`)).toBe("issue");
	expect(to("/garden.example/hello/issues")).toBe("issue");
	expect(to("/garden.example/hello/pulls/43/1")).toBe("pull");
	expect(to("/garden.example/hello/pulls/44")).toBeUndefined();
	expect(to("/login")).toBeUndefined();
});
