// storybook's sveltekit framework mocks $app/navigation as kit 2 shaped it. until it ships
// kit 3 mocks (storybook 11), this adds what kit 3 added over it: refreshAll, which
// replaces invalidateAll
export * from "@storybook/sveltekit/internal/mocks/app/navigation";
import {
	afterNavigate as mockAfterNavigate,
	invalidateAll
} from "@storybook/sveltekit/internal/mocks/app/navigation";
import type { AfterNavigate } from "@sveltejs/kit";

export const refreshAll = invalidateAll;

const entered = (): AfterNavigate =>
	({
		type: "enter",
		from: null,
		to: { url: new URL(location.href), params: {}, route: { id: null } },
		willUnload: false,
		complete: Promise.resolve()
	}) as unknown as AfterNavigate;

export const afterNavigate = (callback: (navigation: AfterNavigate) => void): void =>
	mockAfterNavigate((navigation?: AfterNavigate) => callback(navigation ?? entered()));
