First release of Broom, an app that frees disk space and asks before it deletes.

**Highlights**

- Type what you want, such as "clear temp", "clean my Rust projects" or "clean everything except Chrome". Broom shows a plan and waits for your approval
- See your junk as piles on the floor, sized by the space they use. Click one to open it
- Clears system temporary files, browser and app caches, and developer caches, including Docker, npm, pnpm, pip, Gradle, Go and Xcode
- Clears build folders only in projects untouched for 14 days (you can change this), and saves installers first
- Finds duplicate files, blurry photos, old screenshots, and old photos and videos
- Quarantine for files you aren't sure about, with a size limit and a time limit
- Windows only: Disk Cleanup, unused apps with a leftover check, debloat, and freeing RAM

**Downloads**

- Windows: `Broom-0.1.0-setup.exe`
- Linux (64-bit Intel or AMD): `Broom-0.1.0-linux-x64.tar.gz`. Unpack it and run `install.sh`
- macOS (Apple silicon and Intel): `Broom-0.1.0-macos.zip`

This is an early version. Cache and build deletions can't be undone, so check the plan before you approve it. The apps aren't code-signed, so Windows and macOS will warn you or block them the first time. The Linux and macOS windows haven't been checked by hand yet, only by automated tests.
