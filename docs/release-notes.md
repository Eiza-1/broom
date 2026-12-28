**Added**

- Windows: complete uninstalls. Say "uninstall Valorant" or pick an app, check the list, and Broom removes the app, its services, scheduled tasks, registry entries, saved data and leftover folders. Vanguard goes too, unless another Riot game needs it
- Windows: tick several apps and uninstall them together. The uninstall screen shows the apps being removed, and tells you when one needs an answer
- Windows: when an app's own uninstaller fails, Broom can remove its files, services and registry entries directly
- Windows: clean up after apps that are already gone. Say "clean up leftovers from Epic Games"
- Windows: updates from inside Broom. You won't need to download the setup file again after this one
- Search your files by name, including hidden ones
- Requests can be full sentences, in about 20 languages. The new Commands page has over 100 examples
- Cartoon dirt that Broom digs into and levels as it cleans, and a calm finish with a tick and the space you got back. They're off if you've turned off animations in Windows

**Changed**

- Apps, Debloat, Files and Big folders load by themselves, with app icons
- The Apps page lists every app, with a filter for unused ones
- Results show up as they're found, so you can start before the scan ends. On hard drives, Broom does one heavy search at a time and remembers where your projects are
- After a clean, Broom only checks what it cleaned instead of scanning everything again

**Fixed**

- A problem with one file or app no longer closes Broom

**Downloads**

- Windows: `Broom-0.2.0-setup.exe`
- Linux (64-bit Intel or AMD): `Broom-0.2.0-linux-x64.tar.gz`. Unpack it and run `install.sh`
- macOS (Apple silicon and Intel): `Broom-0.2.0-macos.zip`

Cache and build deletions can't be undone, so check the plan before you approve it. An uninstalled app's saved data can't be brought back either. The apps aren't code-signed, so Windows and macOS will warn you or block them the first time. The Linux and macOS windows haven't been checked by hand yet, only by automated tests.
