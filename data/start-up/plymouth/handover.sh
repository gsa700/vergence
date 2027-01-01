# The start-up screen lets go of the display before the services start: the
# login screen needs it, and so does a text console. Not with --retain-splash:
# that leaves the console in graphics mode, which the kernel then switches away
# from for nobody. Run by Void's first start-up stage.
if command -v plymouth >/dev/null && plymouth --ping 2>/dev/null; then
    plymouth quit
fi
