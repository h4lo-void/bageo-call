# Phone setup: answer calls with a rooted Android phone

The phone is Bageo's line to the phone network. Your SIM is in it. It answers incoming calls without a sound, hands both sides' audio to Bageo, and plays the AI's voice back into the call. Bageo does the AI work. The phone itself does not.

This page covers:

- which phones work
- how to install
- how to connect to the computer
- how to switch between AI answering and a normal phone
- how to put the phone back

How the app is built, its permissions and the protocol are in [`android/README.md`](../../android/README.md).

## Pick the install file first

The current version is 2.7.7 (module v2.7.7, app 2.7.7). Install only one of the two files. Installing one removes the other at the next restart. The app and the settings are kept.

| Install file | For | Name shown in the manager |
|---|---|---|
| `bageo-phone-module-2.7.7.zip` | Bageo running on a computer, a NAS or Docker | **Bageo Uplink (for Bageo on a computer)** |
| `bageo-phone-standalone-2.7.7.zip` | No computer: the whole of Bageo runs on the phone | **Bageo AI Call Agent** (phone-only edition) |

## What the phone does

| Job | What it means |
|---|---|
| Answers an incoming call with no sound | It lets the phone ring for the time Bageo set (3 seconds by default), then answers with no sound. Someone next to the phone cannot hear the call. |
| Switches between AI answering and a normal phone | One switch in the app, or one button in the console. See [Normal phone mode](#normal-phone-mode). |
| Leaves calls you place yourself alone | A call you dial yourself is not connected to the AI. Only an incoming call, and a call Bageo asked to place (an AI call-back, an AI errand), is connected to the AI. |
| Sends texts | When you reply to an appointment, or choose to notify by text, the phone that took the call sends it from its own number. |
| Dials for Bageo | The AI call-back for an appointment result, and a call you handed over on the console's *Errands* page. If the phone is ringing or already on a call, it waits, 10 minutes at most. |
| Picks the right SIM | On a dual-SIM phone, a text and a call each name one of the SIMs. |
| Answers only one call at a time | If a second call comes in during a call, it is refused at once (the other person hears a busy tone), and you are notified *Missed while on another call*. |
| Ends safely when something goes wrong | If it cannot reach Bageo while the phone is ringing: it does not answer, and the call goes to the carrier's missed-call handling or voicemail. If the link to Bageo drops for 3 seconds during a call: it hangs up, so the other person is not left in silence. |

## Which phones work

- Android 10 or newer, rooted with Magisk or KernelSU.
- Install stops if the phone is older than Android 10. The phone-only edition also stops on a 32-bit phone: install the computer edition, or use a 64-bit phone.
- Tried on a real device: Google Pixel (7, 7a, 8, 9) and the MediaTek Redmi K60 Ultra.
- Other rooted phones have not been tested. Test one yourself. After you install, call it from another phone and talk to the AI for about 20 seconds. Bageo adjusts itself and shows the result (see [First use on a new phone](#first-use-on-a-new-phone-test-the-call-audio)).
- Phones with a Samsung Exynos chip mostly do not work, because they have no system path that sends sound into the call.

## Use a spare phone

Once it is installed, this phone is for taking calls:

- Bageo becomes the default phone app and the call-screening app. Google's phone app is disabled, so no call screen appears.
- Do Not Disturb is on. The ring and notification volumes are at zero.
- Turning off *Do Not Disturb while AI answers* during a call, or while a mode switch has not finished, does not treat that silence as yours. Important callers and urgent calls still ring. Do Not Disturb turns off after the call or the switch ends.
- While that is on, an ordinary call the AI does not answer rings and vibrates for you. Silent, vibrate, or Do Not Disturb you set before AI answering is followed. If none was saved, it rings. After the ring, or after you answer and hang up, the phone returns to the quiet state. A call the AI answers stays quiet. Sales calls, blacklist numbers, and calls already judged a scam do not ring because of this.
- During a call the microphone is muted, the speaker is off, and the earpiece volume is at its lowest.

If you do not want that, switch the phone to a [normal phone](#normal-phone-mode), or [put it back](#putting-the-phone-back).

## Install

1. Root the phone with Magisk or KernelSU (not covered here).
2. If this app was ever installed as an ordinary APK, uninstall it first.
3. Copy the install file to the phone. In Magisk or KernelSU, under Modules, choose install from local storage, pick that zip, then restart.
4. Open **Bageo**. The card at the top says, in one line, what the phone is doing now. *Setup steps* below lists what is not done yet (tap a step to see its details). Each step has a button:

   | Step | What to do |
   |---|---|
   | Install the Bageo module | Done after a restart. If it is not done, the module did not take effect. |
   | Allow Bageo to use the phone and microphone | Press *Allow*. |
   | Make Bageo the default phone app | Press *Set*. |
   | Make Bageo the call screening app | Press *Set*. |
   | Let Bageo control Do Not Disturb | Press *Open settings* and allow it. |
   | Do not let Android put Bageo to sleep | Press *Allow*, or Android may stop the service. |
   | Plug into the computer by USB to pair | Turn on USB debugging and connect a USB cable to the computer running Bageo. If you cannot plug in USB (for example Bageo is in Docker): tap *Connect by IP address* (see [Wi-Fi](#wi-fi)). |

   When everything is done, the list folds away. After the phone connects, the card shows that the AI is answering calls. The connection address, *Test connection* and the app version are under *Advanced*.
5. Leave *AI answers my calls* on.

The app works normally without root; the module does that work at boot and when you switch modes. If the root manager asks, allowing or refusing either is fine. Allowing gives root to the whole app, not only to a few commands. The app uses it only as a fallback: to take the phone app role back, to mute the phone, and to answer or hang up when the usual ways fail.

### Updating

After it is installed, Magisk or KernelSU shows a new version when one is published. Install it there, then restart. If it will not install, the message says why.

Install the new zip over the old module the same way, then restart. The mode, the connection address and the permissions are kept. An official release and a build of your own are signed differently. To switch between them, remove the module and restart first.

## Connect to the computer

### USB (recommended)

1. On the phone, under Settings → About phone, tap the build number seven times, then under System → Developer options turn on USB debugging.
2. Connect the phone to the computer running Bageo.
3. When the phone asks "Allow USB debugging?", tap Allow, and tick Always allow.

That is all. Bageo finds the phone, forwards the app's default local address (`ws://127.0.0.1:8765`) over the USB cable automatically with `adb reverse`, and starts the app's service. By default it checks every 15 seconds, so unplugging and plugging back in, or a restart on either side, recovers by itself.

One computer can take several phones. Each answers its own number.

Bageo and the app check each other's identity before they send data. *Forget Wi-Fi connection* in the app clears the pairing key. The next USB connection gets a new one. An app that is too old can still connect, but Bageo does not accept the calls and texts it sends. The *System* page marks it *Connection not verified: update the Bageo app on this phone*. Update the app.

### Wi-Fi

Once the phone has been connected over USB, it is paired. After that, unplug the cable and the phone switches to Wi-Fi by itself. Plug the cable back in and it uses USB. The *System* page marks which kind each phone is using now.

- The phone and the computer must be on the same network.
- The first time you pair on Windows, the firewall asks whether to let Bageo use the network. Allow it on private networks.
- The phone's Wi-Fi port for Bageo is the console port plus 1 by default (8788; change it with `PHONE_WIFI_PORT`). The phone tries the computer's IP address first, then `bageo.local`.
- The connection is always encrypted.
- *Settings → Advanced* in the console has two items. Turn off *Phones can also connect over Wi-Fi* and the phone can use only USB. A phone that was on Wi-Fi drops at once. *Pair phones again* replaces the pairing key. Use it if a phone is lost. After that, each phone has to be connected over USB once more.

**If you cannot plug in USB, pair by IP address** (Bageo in Docker, or on another computer):

1. On the console's *System* page, under *Pair a phone by IP address*, press *Get a pairing code*. The code is good for 10 minutes, and works once. Opening the console from another device needs a console password set first.
2. In the Bageo app on the phone, tap *Connect by IP address*, and enter Bageo's IP address and port (for example `192.168.1.20:8787`) and the pairing code.

The phone remembers the address and connects again after a restart. Five wrong tries from the same device means waiting for a new pairing code. Getting another one replaces the old code. *Phones can also connect over Wi-Fi* has to be on.

Pairing by IP address needs phone app 2.5.2 or later. If an older app enters the code, someone on the same network may see it, so that code stops working at once. Update the app, then get a new pairing code.

## First use on a new phone: test the call audio

Phones differ in how the app plays sound into a call. Call the new phone from another phone and talk to the AI for about 20 seconds. Bageo finds a setting that works. A new phone sends one notification the first time it connects, and another with the result when the test is done.

The console's *System* page and the app show the result:

| What it shows | What it means | What to do |
|---|---|---|
| *Call this phone for about 20 seconds to tune audio.* | There has not been a long enough call. | Make the test call above. |
| Nothing shown | The first setting was fine for the whole call. | Nothing to do. |
| *Call audio was adjusted automatically* | The sound dropped. Bageo changed the setting, and the new one is fine. | Nothing to do. |
| *Audio settings changed. Call again to test.* | You said you did not hear it. Bageo switched to another set. | Make another test call. |
| *Call audio problem noted.* | You said you did not hear it on a Google Pixel, and it has no other set to try. | Report the phone (see "Report the phone" below). |
| *Audio problem. See “First use on a new phone”.* | The AI's voice dropped, and there is no other set of settings to switch to (Google Pixel only measures and does not switch; other phones have tried every set). | Make another test call; if it is still the same, report the phone (see "Report the phone" below). |
| *This phone can't play AI audio on calls.* | This phone does not allow it. | Report the phone (see "Report the phone" below). |

After the test call, this phone's card on the *System* page asks *Did you hear the AI on that call?* Press *Yes* and it does not ask again. Press *No*, and Bageo switches to another set. Make another test call.

A notification is sent only in these cases: a new phone that has not been tested, the result of a test, and the sound becoming a problem or unsupported. A known-good Google Pixel does not get one.

**Why a phone is not supported.** After each call, Bageo's log has a line `uplink health`. The `reason=` on it is the cause:

- `no_telephony_device`: the phone listed no audio output for calls, so the AI's voice has nowhere to play.
- `prefer_rejected`: the phone has that output, but refused to send the app's audio there. Check that the module is installed, and that the phone was restarted afterwards.
- `track_rejected`: the output is there, but no setting could open an audio path on it.

**Report the phone.** If it shows a problem or unsupported, or you keep pressing *No*, open an issue with the phone model and that `uplink health` line (it has no phone number and no call content). See [Reporting a problem](TROUBLESHOOTING.md#reporting-a-problem).

## Day to day

- While the service is running, the app shows one ongoing notification. It also starts itself after a restart.
- In the phone-only edition, notifications are under *Settings → Notifications*. Each row has its own switch. Tap a row to set how it appears, its sound and vibration, and press *Try it* to send a sample.
- To use the phone yourself, switch it to a [normal phone](#normal-phone-mode).
- To stop the AI on every phone at once, turn off *AI answers calls* under *Settings → Basics* in the console (the call is answered and hung up at once).
- A dual-SIM phone tells Bageo which SIM each call reached. The opening language follows *Languages for each SIM* under *Settings → Advanced*. A text and a call-back go out from the same SIM.
- When Bageo has a console address, the app shows an *Open the web console* button. The address comes from *Address in notifications*. If that is empty and the console is open to the local network, the computer's local-network address is used automatically.

## Normal phone mode

The phone has two modes. You can switch at any time except during a call:

| Mode | What happens |
|---|---|
| *AI answers my calls* (the default) | The state described under [Use a spare phone](#use-a-spare-phone). |
| Normal phone | Calls ring as usual, and you answer them yourself. The AI does not answer, nothing is muted, and Google's phone app is back. |

**Switch on the phone:** open Bageo and turn the *AI answers my calls* switch at the top off or on. Wait a few seconds. The card shows *Normal phone mode*, or that the AI is answering again. Right after the phone starts, the line under the title shows “Phone just started. Please wait.”, and the switch is made once the phone is ready. If the app is closed before that, turn the switch again.

**Switch from the console:** on the *Phones* card of the *System* page, each connected phone shows its current mode and a button: *Switch to normal phone* (a confirmation comes first) or *Let the AI answer again*. A phone whose app is too old shows *Update the phone app to switch modes.*.

### What a switch changes

Switching to a normal phone changes these settings, in order:

1. Bageo is no longer the call-screening app.
2. Do Not Disturb is turned off.
3. The ringer mode goes back to normal, and each volume is restored to the value from before the last switch to AI mode. If none was saved, or the saved value is 0, half of the maximum is used.
4. The microphone is no longer muted, and the earpiece volume is no longer pinned at the minimum.
5. Last, Google Phone is enabled again and set as the default phone app. A phone without Google Phone uses Android's built-in phone app.

The module makes these changes as root. The app itself does not need root. In normal-phone mode, Bageo's service stays connected, so you can switch back from the console, but it does not answer, does not mute, and does not touch any call.

Switching back to *AI answers my calls* saves the current volumes first, then takes over again: Bageo becomes the phone app and the call-screening app, Google Phone is disabled, Do Not Disturb is on, and the volumes go to zero.

### When a switch does not finish

- The app and the console say which step failed. Switching again redoes every step. If it did not finish, the app also redoes it the next time it starts.
- If the app says the Bageo module is not running: in Magisk or KernelSU, check that the module is enabled, then restart.
- What the app shows is the mode the phone is actually in. It changes only after the switch finishes. If switching to AI answering fails, the phone falls back to a normal phone.
- If the app says Do Not Disturb is still on while switching to a normal phone: on the phone, open Settings → Modes, turn off the mode the app names, and switch again.
- If the console hears nothing back from the phone within 15 seconds, it shows *Result not confirmed yet. Refresh this page in a moment.* Refresh later and you will see the mode the phone reported.

### Switch with adb

To switch from the computer's `adb`, without touching the phone's screen, it takes effect at once:

```text
adb shell am start-foreground-service -n com.pixelcallai.streamer/.CallAudioService -a com.pixelcallai.streamer.SET_ENABLED --ez enabled false
```

Change it to `--ez enabled true` to switch back to AI answering.

The mode is stored on the phone at `/data/adb/pixelcallai/mode`. A module update and a restart do not remove it. If the contents are `normal`, it is a normal phone. If the file is missing, or the contents are anything else, it is AI mode.

## The audio helper

Some phones will not let the app send sound into a call by itself. The module includes a small root program, `bageo-audio-helper`. The app asks it to adjust the audio only when it needs to. A phone that does not need it does not run it. It does not stay running. After about a minute idle, it ends itself. A setting changed during a call is put back when the call ends. One that cannot be put back is kept and retried, 5 times at most.

If something seems wrong, run it as root (`adb shell su -c '…'`). The program is at `/data/adb/modules/pixelcallai_uplink/bin/bageo-audio-helper` (the phone-only edition's folder is `bageo_ai_call_agent`):

1. See the state: `bageo-audio-helper status`
2. Put the settings back: `bageo-audio-helper restore`. If 5 tries still cannot put them back, use `restore --force`.
3. Give up on a setting that can never be put back: `bageo-audio-helper restore --discard`
4. Turn it off: `bageo-audio-helper disable`
5. If it still will not, restart the phone.

## Putting the phone back

1. In the Bageo app, turn off the *AI answers my calls* switch at the top to switch back to a [normal phone](#normal-phone-mode) first. That restores Google Phone, the ringer and the volumes, and turns Do Not Disturb off.
2. In Magisk or KernelSU, disable or remove the Bageo module, then restart.

   If the phone will not boot, use the root manager's safe mode, or from recovery, as root: for the computer edition, `touch /data/adb/modules/pixelcallai_uplink/disable`. For the phone-only edition, `touch /data/adb/modules/bageo_ai_call_agent/disable`.

   The `/data/adb/pixelcallai/` folder is left in place. If you do not plan to install Bageo again, delete that too.
3. If you removed the module without switching first: Google Phone does not come back on its own, and Do Not Disturb does not turn off on its own. Enable the phone app again with these commands:

   ```text
   adb shell su -c "pm enable com.google.android.dialer"
   adb shell su -c "pm enable com.google.android.dialer/com.android.incallui.InCallServiceImpl"
   adb shell su -c "pm enable com.google.android.dialer/com.android.incallui.InCallActivity"
   adb shell su -c "pm enable com.google.android.dialer/com.android.incallui.LegacyInCallActivity"
   adb shell su -c "cmd role add-role-holder android.app.role.DIALER com.google.android.dialer"
   adb shell su -c "telecom set-default-dialer com.google.android.dialer"
   ```

4. In the system settings, turn off Do Not Disturb, and put the volumes back.

## When it will not work

See [Troubleshooting](TROUBLESHOOTING.md), and the table at the end of [`android/README.md`](../../android/README.md#troubleshooting).

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
