# GNOME focus detection feasibility

The first useful feature is switching profiles by focused app on Wayland.
Keep window enumeration and activation out of the first implementation.

## What we could verify

The XPS reported `com.t3tools.T3Code` through Hyprland. Its session bus had
no owner for org.gnome.Shell, org.kde.KWin or org.openmasterhub.Focus.
This verifies the test environment only. A GNOME Shell session is still needed
to check app identifiers, lock transitions and extension lifecycle.

In 2.8.0 the Linux focus code in `crates/masterhubd/src/focus` already has a
KWin script reporting a class over the session bus. The daemon owns
`org.openmasterhub.Focus` and receives `org.openmasterhub.Focus1.ActiveWindow`
at `/org/openmasterhub/Focus`. Extract that receiver from KDE startup so GNOME
does not load a KWin script. Give GNOME an explicit unsupported result for
window listing and raising to avoid falling through to KDE.

## Proposed first implementation

1. Offer an optional Shell extension using the [GNOME 45 module
   format](https://gjs.guide/extensions/upgrading/gnome-shell-45.html).
   Declare only Shell versions tested in a real session.
2. Observe [focus-window](https://mutter.gnome.org/meta/property.Display.focus-window.html)
   on the display. Read [get_wm_class](https://mutter.gnome.org/meta/method.Window.get_wm_class.html)
   and fall back to the app ID from Shell.WindowTracker. Send only the class
   or ID. Report empty focus on lock or loss of focus. Never send titles.
3. Require a handshake before reporting the backend available. Verify the
   caller against the current unique bus owner of org.gnome.Shell. Shell
   ownership alone cannot tell us whether the extension is enabled.
4. Send current focus asynchronously on enable and on daemon owner change.
   Invalidate outstanding callbacks on disable, disconnect signals and clear
   cached focus on sender loss. Handle extension disable explicitly because
   Shell may retain its bus name. Keep manual profile pins authoritative.

## Validation before submission

Test sender rejection, owner changes and late callbacks on a private bus.
On GNOME Wayland, compare native, XWayland and Flatpak identifiers with
profile rules. Check empty desktop, lock and unlock, manual pin and unpin,
both startup orders, extension disable and re-enable, daemon restart and
a fresh login. Re-run KDE and Hyprland tests after extracting the receiver.
