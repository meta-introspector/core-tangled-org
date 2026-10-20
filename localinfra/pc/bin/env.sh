set -a
[ -f "$here/.env" ] && . "$here/.env"
set +a

TNGL_PC=$here
TNGL_ROOT=$(cd "$here/../.." && pwd)
TNGL_STATE=${TNGL_STATE:-$TNGL_ROOT/.localinfra}
TNGL_CERTS=${TNGL_CERTS:-$TNGL_ROOT/localinfra/certs}
TNGL_OFFLINE_GID=${TNGL_OFFLINE_GID:-5000}

set -a
. "$here/ports.env"
. "$here/commands.env"
for svc in $("$here/bin/services"); do
	for f in ports.env commands.env; do
		[ -f "$here/services/$svc/$f" ] && . "$here/services/$svc/$f"
	done
done
set +a

export TNGL_PC TNGL_ROOT TNGL_STATE TNGL_CERTS TNGL_OFFLINE_GID
# stack hosts resolve to loopback, which the did resolver refuses without this
export IDRESOLVER_DEV=1
PATH=$TNGL_PC/bin:$PATH
export PATH
