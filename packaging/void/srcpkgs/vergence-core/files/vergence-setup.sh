# Vergence: a reminder at each text-console login until its setup has run.
# The package enables nothing by itself, and the note its install prints
# scrolls past among everything else being installed; without the setup
# there is no login screen. vdm enabled is the sign the setup ran.
if [ -d /var/service ] && [ -d /etc/sv/vdm ] && [ ! -e /var/service/vdm ]; then
	case $- in
	*i*) printf '\nVergence is installed but not set up yet. Run this once:\n\n    sudo vergence-setup\n\n' ;;
	esac
fi
