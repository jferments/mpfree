<!--
status: changing
covers: rust/mpfree-creator rust/mpfree-stick tools/mpc-one/stick rust/mpfree-app/src/setup.rs
checked: 2026-11-30 2b90fd20
-->

# Installing MPFree

MPFree runs from a USB stick that you make on your computer with **MPFree Installer**. You don't need a terminal, a network cable or any typing. It takes about half an hour, most of it waiting:

1. Update your MPC to the factory software MPFree supports, with Akai's own instructions.
2. Download MPFree Installer for your computer, and make the stick with it from Akai's update file.
3. Switch on the MPC's developer mode, put the stick in and tap **Yes** once, so the MPC knows to start MPFree when the stick is in.
4. Wait while MPFree's first start backs up your MPC and brings in its drum kits and samples. You can leave either out, to play sooner, and do it later.

> [!WARNING]
> MPFree has only been tested on the **MPC One (Gen 1)**, the original MPC One. The installer is new: it has made sticks on Linux, and once on Windows 11; the Mac version has not yet made a stick, and the first release (0.2.0, a beta) is being tried on an MPC before it is published. Until then the releases page is empty, and you can build the installer yourself on a Linux computer: [MPFree's README](https://github.com/jferments/mpfree#make-an-mpfree-usb-stick) walks you through it.

## Download MPFree Installer

MPFree Installer is on [MPFree's releases page](https://github.com/jferments/mpfree/releases/latest). Take the one file for your computer:

| Your computer | The file |
|---|---|
| Windows 10 or 11 (64-bit) | **MPFree-Installer-…-windows-x64.exe** |
| Mac with macOS 11 or newer (Apple silicon or Intel) | **MPFree-Installer-…-macos.dmg** |
| Ubuntu 22.04 or newer, Debian 12, Linux Mint 21 or newer | **mpfree-installer_…_amd64.deb** |
| Any other 64-bit Linux | **MPFree-Installer-…-x86_64.AppImage** |

Each version of the installer carries that version of MPFree: a new MPFree comes as a new installer. To see whether there is a newer one, click **Newer version?** at the top of the installer: it opens the releases page in your browser. The installer never connects to the internet itself.

## What you need

- An **MPC One** (the original model).
- A **computer** running Windows, macOS or Linux.
- A **USB stick of 16 GB or more**. 32 GB is better. MPFree runs from it and keeps everything on it: your work, the MPC's own samples, and a backup of your MPC (about 8 GB). Everything already on the stick is erased.
- The **firmware update file** for the MPC One from Akai's website, version **MPC 3.10.1**: the **USB** update, a single `.img` file. Akai's download page also offers updates for a computer (PC and Mac); those won't do. MPFree never comes with any of Akai's files: it uses your own copy.

## 1. Update your MPC to 3.10.1

Follow Akai's instructions to update your MPC One to **MPC 3.10.1**, and keep the update file you downloaded. When Akai's page asks how you want to update (PC, Mac, USB and so on), choose **USB**: that download is the `.img` file the installer needs. If your MPC already runs 3.10.1, just download the USB update for 3.10.1 again from Akai. The installer's **Get it from Akai** button opens Akai's download page.

MPFree only works with the exact factory software it was made for. The installer checks the update file and tells you if it is the wrong one.

## 2. Make the stick

1. Open **MPFree Installer**.
   - **Windows:** open the `.exe` you downloaded. Nothing is installed: it runs as it is, and you can delete it afterwards. It isn't signed yet, so the first time Windows shows "Windows protected your PC". Click **More info**, then **Run anyway**.
   - **macOS:** open the `.dmg` you downloaded and drag **MPFree Installer** onto the **Applications** folder beside it, then open it from Applications. It isn't signed by Apple yet, so the first time macOS refuses to open it (click **Done**). Open **System Settings > Privacy & Security**, scroll down, click **Open Anyway** next to MPFree Installer's name (it shows for about an hour after you tried), and enter your password. After that it opens normally.
   - **Linux, the .deb:** double-click it and install it (your computer asks for your password). **MPFree Installer** is then in your apps.
   - **Linux, the AppImage:** allow it to run as a program (right-click, **Properties**, **Allow executing file as program**), then double-click it.
   The installer opens on **Make a stick**, with three numbered steps; each number turns into a green tick when its step is done. Its other pages are along the top: **Copy the backup** and **Take MPFree off my MPC**. **Newer version?** and **Help** are at the top right, and **Advanced**, for developers only, is at the bottom ([below](#advanced-for-developers)).
2. In step **1, Get Akai's update file**, the installer looks in your Downloads, Desktop and Documents folders and says **Found Akai's 3.10.1 update**, with a green tick and the file's name under it (rest the pointer on the name to see where it is and Akai's build number). If you haven't downloaded it yet, click **Get it from Akai**: Akai's download page opens in your browser. Choose the MPC One's USB update there; once the download is in your Downloads folder, the installer picks it up by itself. If it is somewhere else, open **Use a different file**, then drag the file onto the installer's window, or type where it is (the file, or the folder it is in) and press Enter.
3. Put the USB stick into the computer. In step **2, Pick your USB stick**, click it. The installer lists only USB sticks, never your computer's own disks: each with its name and size, and under it the names of the drives on it now and, on Windows and Linux, the USB port it is in. A USB device with nothing in it, such as a card reader with no card or a keyboard's built-in drive, isn't listed. Check it is the stick you mean; if you're not sure, take any other USB drive out.
4. In step **3**, under **When the MPC first starts MPFree**, leave **Back up my MPC** and **Copy in Akai's drum kits and samples** ticked, or untick one to leave it out ([below](#leaving-out-the-backup-or-akais-kits)). Then click **Make the stick** (until steps 1 and 2 are done, the line beside it says what is missing). The installer shows the stick once more, with its drives, how full they are and where it is plugged in; tick **Yes, erase this stick**, and click **Erase and make the stick**.
5. Your computer asks for your password (on Windows: "Do you want to allow this app to make changes?", click **Yes**). The installer needs it to write the stick.
6. Wait. The installer unpacks the MPC's system from the update file, adds MPFree, writes the stick and reads it all back to check it. This takes a few minutes. Keep the stick in until it says **The stick is ready**.
7. Eject the stick (on macOS: click the eject button next to **MPFREE** in the Finder; on Windows: **Safely Remove Hardware**), and take it out.

If the stick already had MPFree on it, your MPFree settings, work and backups on it are kept, and only MPFree itself is replaced.

## 3. Let the MPC start MPFree (once)

The MPC needs a small start-up helper so that it starts MPFree when the stick is in. You add it once, with Akai's **developer mode** and one tap:

1. Switch the MPC on without the stick. The factory software starts as usual.
2. Press **MENU**, open **Preferences**, then **Enhancements**, and switch on the **developer panel**.
3. Hold **SHIFT** and press **MENU**, then choose **Developer**, and switch developer mode on.
4. Put the stick into one of the MPC's USB ports. The MPC asks whether to run the script on the stick (`autorun.sh`). Tap **Yes**.
   If it hasn't asked after a minute, switch the MPC off, and on again with the stick in: it asks once the factory software is up.
5. A few seconds later the script switches developer mode off again, the MPC restarts by itself, and MPFree starts from the stick.

The helper is three small files in the MPC's own storage. It changes nothing else, and nothing in the factory software. Switch on without the stick, and the factory software starts as before.

**If the MPC doesn't restart,** the script stopped and changed nothing. Put the stick into your computer: it shows a drive called **MPFREE**, and the file **setup-log.txt** on it says why. The most common reason is an MPC that runs a different version from the update file the stick was made with.

## 4. The first start

The first time MPFree starts, it sets itself up before you can play. It can take 20 to 30 minutes in all, once (less if you left the backup or Akai's kits out); the stick's speed decides most of it. The screen always says what it is doing, and one progress bar covers the whole setup: it moves as the data is copied, and once MPFree has measured how fast the stick is, the screen says how long is left.

1. **Preparing the stick for its first start.** Over the startup screen, MPFree makes the space on the stick for your sounds and settings. This takes a few seconds.
2. **Backing up your MPC, so you can always go back.** MPFree copies everything in the MPC's own storage onto the stick: the factory software, your projects, samples and settings (about 8 GB), then **checks the backup on the stick** by reading it all back. It only reads the MPC's storage: it never writes it, and checks that nothing was written. This is the longest step. It is left out if you unticked **Back up my MPC**.
3. **Extracting Akai drum kits and samples.** From the backup on the stick (or, if you left the backup out, straight from the MPC's own storage, which it only reads, as for the backup), MPFree makes drum kits from the MPC's factory drum programs, and copies its factory samples into your library, where **BROWSE** finds them in the **Akai factory** folder: a kit for each of the MPC's drum kits, which loads onto the pads whole as any kit does (**+** opens it to show its sounds one by one), then **Instruments** (the MPC's keygroup instruments, one folder each) and **Other sounds**. Your own projects and sounds on the MPC (its **MPC Documents**) are not copied there; they are in the backup.

**Keep the stick in and the MPC on until the pads light up.** If the first start is interrupted, nothing is harmed: MPFree tries again at the next start (up to three times), and plays with its own drum kits meanwhile.

When it is done, the Play page opens with the MPC's own drum kits first, then MPFree's own, then its three free kits of recorded drums (Big Rusty Drums, Swirly Drums and VCSL Percussion). From now on MPFree starts in about 16 seconds.

> [!MPC]
> The MPC's drum kits and samples are made from your own MPC, on your own stick. MPFree never shares them, and the installer never gives them out.

### Leaving out the backup or Akai's kits

The installer's two boxes under **When the MPC first starts MPFree** are both ticked to begin with. Untick one to leave it out of the first start:

- **Back up my MPC** (10 to 20 minutes, about 8 GB on the stick). Without it there is no way back for your MPC on the stick yet. Akai's kits are then read straight from the MPC instead, in about 10 minutes.
- **Copy in Akai's drum kits and samples** (about 10 minutes). Leave it off if MPFree's own kits are all you want.

With both off, MPFree is ready to play about a minute after the MPC restarts. You can do either later, from MPFree: **SHIFT + MENU** (Prefs), then the **System** tab's **Backup and Akai kits** card ([Prefs](../reference/prefs.md#backup-and-akai-kits)). It happens at the next start, with the stick in.

> [!NOTE]
> Reading Akai's kits straight from the MPC, without a backup, is new and hasn't been checked on an MPC yet. Until it has, leave **Back up my MPC** ticked if you want Akai's kits.

## 5. Check that developer mode is off

While developer mode is on, anyone on the same network as the MPC can get into it with no password. The script in step 3 switches it off as it finishes. This is new and hasn't been checked on an MPC yet, so the next time you use the factory software, check:

1. Switch off, take the stick out, and switch on. The factory software starts.
2. Hold **SHIFT** and press **MENU** and choose **Developer**. If developer mode is on, switch it off.

MPFree's start-up helper stays on the MPC when developer mode goes off. That too hasn't been checked on an MPC yet: if MPFree no longer starts with the stick in, do step 3 again.

## Keep a copy of the backup on your computer

The backup on the stick is the way back if anything ever goes wrong with your MPC. Keep a copy on your computer too. When you put an MPFree stick into the computer and this computer has no copy yet, the installer offers it on its first page: click **Copy it now**. Or:

1. Put the stick into the computer and open the installer.
2. Choose the **Copy the backup** tab.
3. Choose the stick, check the folder (**MPFree backups** in your home folder), and click **Copy the backup**.

The installer copies the newest backup and checks every byte of the copy against the stick. It doesn't change anything on the stick. The backup holds your own projects and your MPC's serial numbers: keep it safe, and don't share it.

## Updating MPFree on the stick

When there is a new version of MPFree, download the new installer ([Download MPFree Installer](#download-mpfree-installer)) and put it on the same stick. Your backup, settings, work and the Akai kits and samples stay on the stick, so there is no long first start again.

1. Put the stick into the computer and open the new installer. Step 1 finds Akai's update file as before.
2. In step **2, Pick your USB stick**, click the stick. The installer sees that it already has MPFree, and step 3 becomes **Update MPFree**.
3. Leave **Update and keep my stuff** chosen, and click **Update MPFree**. Approve your computer's password prompt.
4. When the installer says **MPFree is updated**, put the stick back into the MPC and turn it on. MPFree starts with your settings and files.

To bring in Akai's kits and samples if you left them out of the first start, tick **Also copy in Akai's kits**; if they are on the stick already, nothing changes. If you'd like a new backup of your MPC as well (after an Akai update, say), tick **Also make a new backup of my MPC** under **Update and keep my stuff**. The next start then backs up your MPC again, which takes 20 to 30 minutes and about 8 GB on the stick, and the backup already there stays. Without it, if MPFree's first start uses the backup already on the stick, the screen says for a few seconds when that backup was made and whether on this MPC. A backup of another MPC is never used for yours: MPFree backs up yours too.

You don't need developer mode again: the helper is already on the MPC. If the stick was set up by an earlier MPFree, its first start after the update may sort the Akai samples into a folder per kit, which takes a minute or two; what is left of the old folders goes to the **Trash**. If the installer can't keep what is on the stick (a stick from a much older or newer MPFree), it stops before writing anything and says so: copy the backup to your computer first, then choose **Erase it and start fresh**. An update never erases a stick that isn't MPFree's: if a stick only looked like one (it has a drive called **MPFREE**, say), the installer stops before writing anything, and step 3 then offers **Make the stick**, which erases it only once you tick **Yes, erase this stick**.

To start the stick afresh instead, choose **Erase it and start fresh** in step 3. That erases the backup on the stick, your MPFree settings and work too, and the next start backs up your MPC again. The buttons need no setting up again: every button on the MPC One works from the first start. (For a stick the installer doesn't recognise as MPFree's, the same choice is **Erase MPFree's data on the stick too** under **Advanced**.)

After an update of the MPC's factory software, the MPC starts the factory software even with the stick in: it only starts MPFree from a stick made for the version it runs. Make the stick again from the new update file, once MPFree supports it. If MPFree still doesn't start, do step 3 again: Akai's update may have removed the helper.

## Removing MPFree

To use the factory software, just switch on without the stick. MPFree changes one thing on the MPC, the small start-up helper from step 3. To take it off as well, you turn the stick into a **removal stick** and let the MPC run it once:

1. In the installer, choose the **Take MPFree off my MPC** tab. Choose the stick and click **Make it a removal stick**. A removal stick no longer starts MPFree; your MPFree settings, work and backups on it are kept.
2. Put the stick into the MPC and switch on. The factory software starts, not MPFree.
3. Switch developer mode on as in step 3 above, and tap **Yes** when the MPC asks to run the script.
4. The script switches developer mode off again, and the MPC restarts into the factory software. The helper is gone; nothing else on the MPC changed. If the MPC asks to run the script again, tapping **Yes** does nothing, and **No** is fine too.

Then check that developer mode is off, as in step 5.

**Changed your mind?** On the same page, click **Make it an MPFree stick again**: the stick starts MPFree again, with your settings and work. If you already took the helper off the MPC, do step 3 again to put it back.

## Advanced (for developers)

**Advanced**, at the bottom of the installer's **Make a stick** page, is closed to begin with. Its settings are for MPFree's developers: they are dangerous and untested, and a wrong one can stop the stick from starting MPFree. Leave it closed to make a stick for playing.

- **Developer SSH:** a way in over Ethernet ([below](#developer-ssh-for-developers)).
- **Take any Akai update (unsupported):** makes a stick from an Akai version MPFree doesn't support yet. Such a stick may not start.
- **Erase MPFree's data on the stick too:** for an MPFree stick the installer doesn't recognise; step 3 asks this itself when it does.

While any of them is changed, an orange line above **Make the stick** and in the question before erasing says which.

## Developer SSH (for developers)

The installer can give the stick a way for developers to log in to the MPC over Ethernet while MPFree runs. It is off unless you turn it on, and musicians don't need it.

1. In the installer, open **Advanced** at the bottom of **Make a stick** and tick **Developer SSH**.
2. Under **Your public key file**, the installer fills in your usual SSH public key (`~/.ssh/id_ed25519.pub`, for example) if you have one, and says **A public key** with a green tick. If you have none, click **Make a key for me**: it makes `mpfree_ed25519` (keep it private) and `mpfree_ed25519.pub` in the `.ssh` folder of your home folder.
3. Make the stick as above. The installer's **Details** list shows the stick's host key, starting with `SHA256:`. Note it.
4. Plug an Ethernet cable from the MPC's Ethernet port into your router (or into your computer, with its internet sharing on). Start MPFree, and find the MPC's address in your router's list of devices.
5. Connect, as root, on port 2222, with your key. On Linux, macOS or Windows (PowerShell), with the key the installer made:

   ```
   ssh -i ~/.ssh/mpfree_ed25519 -p 2222 root@ADDRESS
   ```

   with the MPC's address in place of `ADDRESS`. The first time, `ssh` shows the stick's host key: check it matches the one you noted, then type `yes`.

Only key logins work: there is no password, and only for root, on port 2222.

Each stick has its own host key, made when the stick is made. To turn it off, untick **Developer SSH** and make the stick again; the stick then has no SSH server at all.

### Keeping Akai's developer mode on

The script in step 3 switches Akai's developer mode (and its SSH on port 22) off as it finishes. To keep it on, put an empty file named `keep-developer-mode` on the stick's **MPFREE** drive before you tap **Yes**. A stick made with developer tools keeps it on by itself.

**Warning: as Akai ships it, developer mode's SSH on port 22 lets anyone on the same network log in to the MPC as root, with no key and no password.** This is Akai's SSH, not the stick's: it is open whenever the MPC runs the factory software with developer mode on, and `keep-developer-mode` leaves it on. While it is on:

- Keep the MPC off Wi-Fi and off any network you share: connect it by an Ethernet cable straight to your computer.
- When you're done, switch developer mode off: hold **SHIFT**, press **MENU**, choose **Developer** and switch it off. The MPC restarts, and Akai's SSH settings go, with any key you added.
- Or lock it to your key, the way Akai's own login message gives. This changes two files in `/data/ssh` on the MPC (its data partition, never the system), with the MPC on the cable and developer mode on, and `ADDRESS` the MPC's address:

  1. Add your public key (here the one the installer made). On Linux, macOS or Windows (PowerShell):

     ```
     cat ~/.ssh/mpfree_ed25519.pub | ssh root@ADDRESS 'cat >> /data/ssh/authorized_keys'
     ```

  2. Empty the file that lets anyone in, and have the SSH server read its settings again:

     ```
     ssh root@ADDRESS ': > /data/ssh/sshd_config.d/allow-access.conf && systemctl reload sshd.service'
     ```

  3. Check it. A login with no key must now be refused, and a login with your key must get in:

     ```
     ssh -o PubkeyAuthentication=no -o IdentityAgent=none root@ADDRESS true
     ssh -i ~/.ssh/mpfree_ed25519 root@ADDRESS true
     ```

  Undo, and the way back if your key doesn't get in after step 2: switch developer mode off, then on again. Akai then puts its open settings back, and you can start again from step 1.
