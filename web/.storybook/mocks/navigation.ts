// storybook's sveltekit framework mocks $app/navigation as kit 2 shaped it. until it ships
// kit 3 mocks (storybook 11), this adds what kit 3 added over it: refreshAll, which
// replaces invalidateAll
export * from "@storybook/sveltekit/internal/mocks/app/navigation";
import {
	afterNavigate as mockAfterNavigate,
	invalidateAll
} from "@storybook/sveltekit/internal/mocks/app/navigation";
import type { AfterNavigate, BeforeNavigate, NavigationTarget } from "$app/navigation";
import { onMount, settled } from "svelte";

export const refreshAll = invalidateAll;

const entered = (): AfterNavigate =>
	({
		type: "enter",
		from: null,
		to: { url: new URL(location.href), params: {}, route: { id: null } },
		willUnload: false,
		complete: Promise.resolve()
	}) as unknown as AfterNavigate;

const beforeCallbacks = new Set<(navigation: BeforeNavigate) => void>();
const afterCallbacks = new Set<(navigation: AfterNavigate) => void>();

const listen = <T>(callbacks: Set<T>, callback: T) =>
	onMount(() => {
		callbacks.add(callback);
		return () => callbacks.delete(callback);
	});

export const beforeNavigate = (callback: (navigation: BeforeNavigate) => void): void =>
	listen(beforeCallbacks, callback);

export const afterNavigate = (callback: (navigation: AfterNavigate) => void): void => {
	mockAfterNavigate((navigation?: AfterNavigate) => callback(navigation ?? entered()));
	listen(afterCallbacks, callback);
};

export const replayNavigation = async (
	from: NavigationTarget,
	to: NavigationTarget,
	apply: () => void
) => {
	const navigation = { type: "goto", from, to, willUnload: false, complete: Promise.resolve() };
	const cancel = () => {};
	for (const callback of beforeCallbacks)
		callback({ ...navigation, cancel } as unknown as BeforeNavigate);
	apply();
	await settled();
	for (const callback of afterCallbacks) callback(navigation as unknown as AfterNavigate);
};
