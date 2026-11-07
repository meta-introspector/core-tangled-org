<script lang="ts">
	import { Toaster } from "svelte-sonner";
</script>

<!-- mounted once at the root. toasts confirm actions on phones, where the control that
     acted is under the thumb or already closed; desktops confirm in place -->
<Toaster
	position="bottom-center"
	mobileOffset={{ bottom: "calc(env(safe-area-inset-bottom) + 1rem)" }}
	duration={2000}
	visibleToasts={1}
	toastOptions={{
		unstyled: true,
		classes: {
			toast: "flex w-full items-center gap-xs rounded-lg bg-background-default px-sm py-xs typography-paragraph-small text-foreground-default shadow-large edge-ring",
			icon: "flex size-4 shrink-0 items-center justify-center [&_svg]:size-4",
			success: "[&_[data-icon]]:text-foreground-success",
			error: "[&_[data-icon]]:text-foreground-danger"
		}
	}}
/>
