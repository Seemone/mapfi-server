MapFi server
============

The measurement server for MapFi, the iPhone app that shows how fast your WiFi
is in every part of your home. Run it on a computer connected to the router by
cable if possible.

Start it
--------

macOS and Linux, in a terminal in this folder:

    ./mapfi-server serve

Windows, in a terminal in this folder:

    .\mapfi-server.exe serve

Leave it running and open the app: the server appears in the list by itself.
Stop it with Ctrl-C. To check that everything works, run "selftest" instead of
"serve".

If your computer warns you
--------------------------

The program isn't signed yet, so your computer may not recognise it.

macOS: if it says the program can't be opened or can't be checked, close the
message and open System Settings > Privacy & Security, then choose "Open
Anyway" next to mapfi-server.

Windows: if "Windows protected your PC" appears, choose "More info", then "Run
anyway". When the firewall asks, allow access on private networks.

Privacy
-------

The server has no login and answers anyone who can reach it, so use it on a
network you trust. It stores no measurements and makes no Internet connections.

Settings, source code and help: https://github.com/Seemone/mapfi-server
