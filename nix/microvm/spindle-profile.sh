# keep this plain sh, alpine's debug shell is busybox ash

# the devshell can overwrite PATH, so the image's goes back on the end
if [ -f /run/spindle/devshell-env.sh ]; then
	spindle_image_path=$PATH
	. /run/spindle/devshell-env.sh
	PATH="$PATH:$spindle_image_path"
	unset spindle_image_path
fi

# where installers put binaries when /usr/local isn't writable
PATH="$HOME/.local/bin:$HOME/.cargo/bin:$HOME/go/bin:$HOME/.deno/bin:$HOME/.bun/bin:$HOME/.npm-global/bin:$HOME/.local/share/pnpm:$HOME/.local/share/pnpm/bin:$PATH"

# PATH from the workflow can't come in as PATH, the profile above resets it
if [ -n "${SPINDLE_PATH_PREPEND:-}" ]; then
	PATH="$SPINDLE_PATH_PREPEND:$PATH"
	printf 'PATH is %s (PATH from the environment is prepended)\n' "$PATH" >&2
fi

export PATH
