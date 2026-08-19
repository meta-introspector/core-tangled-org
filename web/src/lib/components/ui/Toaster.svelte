<script lang="ts">
	import { Toaster, toast } from "svelte-sonner";

	// a list is easier to read than a stack, so toasts only collapse once there
	// are enough of them to take over the screen
	const STACK_ABOVE = 8;

	const expand = $derived(toast.getActiveToasts().length <= STACK_ABOVE);
	const visibleToasts = $derived(expand ? STACK_ABOVE : 3);
</script>

<!-- the top offset clears the topbar, which is h-11.5 plus the safe-area inset -->
<Toaster
	position="top-right"
	theme="system"
	{expand}
	{visibleToasts}
	offset={{ top: "calc(3.5rem + env(safe-area-inset-top))", right: "1rem" }}
	style="--width: 26rem"
	containerAriaLabel="Notifications"
/>
