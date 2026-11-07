import { toast } from "svelte-sonner";
import { mobile } from "#lib/mobile.svelte.ts";

export type CopyStatus = "idle" | "copied" | "error";

interface CopyOptions {
	// names the value, "Copy SHA"; the toast reads "Copied SHA"
	label: string;
	timeout?: number;
	onCopy?: (value: string) => void;
	onError?: (reason: unknown) => void;
}

// on a desktop the trigger confirms in place; on a phone it sits under the thumb or
// closes with its menu, so a toast says it instead. status only reports success once
// the clipboard write has resolved
export const createCopy = (options: () => CopyOptions) => {
	let status = $state<CopyStatus>("idle");
	let timer: ReturnType<typeof setTimeout> | undefined;

	const copy = async (value: string | (() => string)) => {
		const { label, timeout = 2000, onCopy, onError } = options();
		const toasted = mobile.current;
		try {
			const text = typeof value === "function" ? value() : value;
			await navigator.clipboard.writeText(text);
			if (toasted) toast.success(label.replace(/^Copy\b/, "Copied"), { duration: timeout });
			else status = "copied";
			onCopy?.(text);
		} catch (reason) {
			if (toasted) toast.error(`Couldn't ${label.toLowerCase()}`, { duration: timeout });
			else status = "error";
			onError?.(reason);
		}
		clearTimeout(timer);
		timer = setTimeout(() => (status = "idle"), timeout);
	};

	return {
		get status() {
			return status;
		},
		copy,
		stop: () => clearTimeout(timer)
	};
};
