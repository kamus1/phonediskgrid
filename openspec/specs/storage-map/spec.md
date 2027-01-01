# storage-map Specification

## Purpose
Shows what takes up the storage of an iPhone as nested coloured squares.
It covers where the data comes from, over the cable or from Apple's report, and how it is added up.

## Requirements

### Requirement: Map of used space
The window SHALL draw the used space as nested squares, sized by the bytes each item takes and coloured by kind,
next to a list with the same data, in light and dark. Each app SHALL have its own colour, also for what is inside it,
so that apps can be told apart at a glance.

#### Scenario: Go into a block
- **WHEN** a block that has contents is clicked
- **THEN** the map zooms into it and the list shows only its contents, and Esc goes back one level

#### Scenario: Biggest files
- **WHEN** the "Biggest files" tab is chosen
- **THEN** the list shows the biggest files of the current block, biggest first, each with what it belongs to

#### Scenario: Colour of an app
- **WHEN** the data comes from a connected iPhone
- **THEN** each app has the main colour of its icon, adjusted so that the text on it can be read

#### Scenario: Colour without the icon
- **WHEN** a report is opened without the iPhone, or an icon cannot be read
- **THEN** the app gets a colour from its name, the same one every time, and nothing else changes

### Requirement: Scan over the cable
The program SHALL read a connected iPhone and show each photo and video, the size of each app and of its data,
iOS, and the rest as one block. iOS does not show more than that over the cable. Data that an app shares with its
extensions, like the chats of WhatsApp, is not in the size that iOS gives, so it is part of the rest.

#### Scenario: Scan
- **WHEN** an iPhone that is unlocked and trusts the computer is plugged in
- **THEN** the scan starts by itself, and the blocks add up to the used space that the iPhone reports

#### Scenario: Not ready
- **WHEN** the cable, the permission or the USB service of Apple is missing, or the screen is locked
- **THEN** the window says which one and what to do, and goes on by itself once it is solved

#### Scenario: Cable pulled out
- **WHEN** the connection is lost in the middle of a scan
- **THEN** the scan ends with an error that says to check the cable, instead of waiting forever

### Requirement: Space counted once
The copies that iCloud sync keeps in `PhotoData/CPL` SHALL be left out when they are the same size in bytes as a
photo in the camera roll. They share their space with the photo: a real report adds up to the used space only without them.

#### Scenario: Copy of a photo
- **WHEN** a video of 8 GB in the camera roll also has a copy for iCloud
- **THEN** 8 GB are added, not 16

#### Scenario: File listed under two names
- **WHEN** a report lists two paths with the same inode in the same volume
- **THEN** its space is added once

#### Scenario: Total of a report
- **WHEN** a report from iOS 27 is opened
- **THEN** the used and free space are the ones the report gives, and what its files do not explain is shown as "No detail"

### Requirement: Full report from Apple
The window SHALL read Apple's "Disk Space Diagnostics" report (FilesystemMeta) and show every file in it, with those of
System Data. The column of the path is detected, because it is not the same in iOS 18 and iOS 27.

#### Scenario: Report dragged in
- **WHEN** a report is dropped on the window
- **THEN** the map shows apps by name, photos, System Data and iOS

#### Scenario: Report still on the iPhone
- **WHEN** the connected iPhone has a report
- **THEN** it can be opened from the window without copying it by hand

#### Scenario: Another file
- **WHEN** the file is not a report, or it is cut short
- **THEN** the window says so and keeps what it was showing

### Requirement: One file to open
The program SHALL be one executable each for Windows and Linux that opens its own window with a double click,
without a browser, a terminal or anything else of ours to install.

#### Scenario: Open
- **WHEN** the executable is opened
- **THEN** its window appears, and closing that window ends the program

#### Scenario: Apple's USB service is missing
- **WHEN** the computer does not have the service that talks to the iPhone
- **THEN** the window says what to install, and a report can still be opened

### Requirement: Nothing leaves the computer
The program SHALL NOT send anything read from the iPhone outside the computer.

#### Scenario: No network
- **WHEN** the computer has no internet
- **THEN** scanning and opening a report work the same

### Requirement: iCloud Drive on its own
The full report SHALL show the files that iCloud Drive keeps on the iPhone as a block of their own, apart from System
Data, because the settings of the iPhone also show them apart. Over the cable iOS does not show them.

#### Scenario: Files on the iPhone
- **WHEN** a report has files of iCloud Drive that take space
- **THEN** they are in the block "iCloud Drive", those of an app under the name of the app, and not in System Data

#### Scenario: Files only in iCloud
- **WHEN** a file of iCloud Drive takes no space on the iPhone
- **THEN** it is not shown

### Requirement: Where it is
The window SHALL show the real path on the iPhone of the file or folder that is chosen, also when the map shows it
under another name, and copy it with one click.

#### Scenario: Choose a file
- **WHEN** a file is clicked in the map or in the list
- **THEN** a card shows its name, its size and its path, and the file stays marked until it is clicked again or another
  one is chosen

#### Scenario: Inside a folder
- **WHEN** a block is open and no file is chosen
- **THEN** the card is about that block

#### Scenario: Copy
- **WHEN** the button to copy is clicked
- **THEN** the whole path is in the clipboard, even if the card shows only a part of it

#### Scenario: In several folders
- **WHEN** what is shown as one block is in more than one folder of the iPhone, like the data of an app
- **THEN** the card shows all of them, and all are copied, one on each line

#### Scenario: No path
- **WHEN** iOS does not say where something is, or it is a group that the program makes
- **THEN** the card shows no path

### Requirement: How to delete it
The card SHALL say where on the iPhone the chosen thing can be deleted. What else goes away with it is in the note that
appears when pointing at it.

#### Scenario: Photo or video
- **WHEN** a photo or a video is chosen
- **THEN** the card says to delete it in Photos and then in Recently Deleted, because until then it takes the same space

#### Scenario: App
- **WHEN** an app or something of an app is chosen
- **THEN** the card says where its storage is in the settings, and its note what deleting and offloading the app keep

#### Scenario: iCloud Drive
- **WHEN** a file of iCloud Drive is chosen
- **THEN** the card says how to remove the download, which keeps it in iCloud, and its note that deleting it does not

#### Scenario: Cannot be deleted
- **WHEN** something of iOS or of System Data is chosen
- **THEN** the card says that it cannot be deleted by hand

### Requirement: List of folders
The window SHALL also show the same data as a list where folders open in place, chosen with a button next to the grid.
Each row has its size, its share of the folder it is in, how many files it has and when it was last modified.

#### Scenario: From the grid to the list and back
- **WHEN** the view is changed with a block open or a file chosen
- **THEN** the other view shows that same thing, with the folders around it open

#### Scenario: Open a folder
- **WHEN** the arrow of a folder is clicked, or the folder is clicked twice
- **THEN** what it has inside appears below it, and the rest of the list stays as it was

#### Scenario: Sort
- **WHEN** the title of a column is clicked
- **THEN** each folder is sorted by it, and another click turns the order around

#### Scenario: Keyboard
- **WHEN** the arrow keys are pressed
- **THEN** up and down change the chosen row, and right and left open and close its folder

#### Scenario: Not enough room
- **WHEN** the window is too narrow for all the columns
- **THEN** the date, the files and the share are left out as needed, and the name and the size stay

#### Scenario: New data
- **WHEN** a report is opened or the iPhone is scanned again
- **THEN** the view that was in use stays

### Requirement: Date of each file
The program SHALL keep when each file was last modified, and for a folder the newest date inside of it.

#### Scenario: Date in the future
- **WHEN** a file says it was modified after today, because iOS writes there when a cache expires
- **THEN** the date when it was created is used

#### Scenario: No date
- **WHEN** iOS does not give a date, like for the apps over the cable
- **THEN** no date is shown

### Requirement: See the photo or the video
The window SHALL show what a photo or a video of the camera roll looks like, so that it is known before deciding to
delete it. It uses the still picture that the iPhone keeps of each one, so nothing else has to be installed.

#### Scenario: Point at it
- **WHEN** the pointer is on a photo or a video, in the grid or in the list of the biggest files
- **THEN** its picture is in the note beside the pointer

#### Scenario: Choose it
- **WHEN** a photo or a video is chosen
- **THEN** its picture is in the card, and a click on it opens it in the gallery

#### Scenario: Video
- **WHEN** what is shown is a video
- **THEN** a mark on the picture tells it apart from a photo

#### Scenario: Part of a Live Photo that moves
- **WHEN** the iPhone has no picture of a video because it is a part of a Live Photo
- **THEN** the picture of that photo is shown

#### Scenario: iPhone not plugged in
- **WHEN** a report is open and the iPhone is not plugged in
- **THEN** the card says to plug it in to see the picture, and it appears by itself after that

#### Scenario: Another iPhone
- **WHEN** the file on the iPhone that is plugged in does not have the same size and date
- **THEN** no picture is shown, because it could be a different one with the same name

### Requirement: Only the words that are needed
The window SHALL show names, sizes and what can be done, each one only once. Why something is the way it is SHALL be in
the note beside the pointer, and never in paragraphs that are always there.

#### Scenario: A phone is shown
- **WHEN** a phone has been read and nothing is chosen
- **THEN** there is nothing to read but names and sizes, and the same size is not written in two lists

#### Scenario: What cannot be seen inside
- **WHEN** the pointer is on the block that iOS or Android does not explain
- **THEN** the note says it in one line

#### Scenario: Something has to be done
- **WHEN** the program waits for the person, like to unlock the phone
- **THEN** the title says what to do, with one short line below only if it is not enough

#### Scenario: Something would be lost
- **WHEN** the program asks before deleting
- **THEN** the question is short, but it still says what cannot be recovered and what else goes away

### Requirement: Gallery
The window SHALL have a third view, beside the grid and the list, that shows the photos and the videos of the phone big
and one at a time. It starts with the one that is chosen, and leaving it goes back to the view before with the last one
chosen.

#### Scenario: Move
- **WHEN** an arrow of the keyboard is pressed, an arrow of the window is clicked, or a small picture of the row below is
- **THEN** the next or the previous one is shown, by date or by size, as it was chosen

#### Scenario: While it arrives
- **WHEN** a photo is still being read from the phone
- **THEN** its small picture is in its place, until the photo is there with all its detail

#### Scenario: Leave
- **WHEN** Esc is pressed, or the cross is clicked
- **THEN** the grid or the list is back, and the last one that was seen is chosen there

#### Scenario: Delete
- **WHEN** the bin is clicked or the key Delete is pressed
- **THEN** the same question as in the menu is asked, and after deleting it the next one is shown

#### Scenario: Cannot be deleted
- **WHEN** it cannot be deleted from here
- **THEN** the bin is grey, and its note says why

### Requirement: Playing a video
The gallery SHALL play the videos with their sound, reading them from the phone as they are played. The program brings
what it needs to understand them, because many Windows computers do not have it for the videos of an iPhone.

#### Scenario: Play
- **WHEN** the video is clicked, or the space bar is pressed
- **THEN** it starts without having to copy all of it first, and the same stops it and goes on

#### Scenario: Another moment
- **WHEN** the bar of the video is clicked or dragged
- **THEN** it goes on from there

#### Scenario: Another one
- **WHEN** the gallery moves to another one, or it is left
- **THEN** the video and its sound stop

#### Scenario: A computer that cannot follow it
- **WHEN** a video has more pictures than the computer can show in time
- **THEN** it goes on at its speed with fewer pictures, and its sound does not stop

#### Scenario: It cannot be played
- **WHEN** the phone is unplugged, or the video has something that the program does not understand
- **THEN** its small picture stays, with one line that says why

#### Scenario: Nothing is kept
- **WHEN** a photo or a video has been seen
- **THEN** no copy of it stays on the computer

### Requirement: In English or in Spanish
The window SHALL be in Spanish when the system is, and in English if not. It SHALL let the person choose the other one,
and remember it. The names that the phone gives to its files, folders and apps SHALL stay as they are.

#### Scenario: The first time
- **WHEN** the program is opened on a system in Spanish
- **THEN** all its words are in Spanish, with the numbers and the dates as they are written there

#### Scenario: Choose
- **WHEN** the other language is chosen in the menu of the three lines
- **THEN** the window changes at once, without reading the phone again, and it is the same the next time

#### Scenario: A folder with a name that the program uses too
- **WHEN** a folder of an Android is called "Music"
- **THEN** it is still called "Music", because that is its name on the phone

#### Scenario: The steps on the phone
- **WHEN** the program says where to go on the phone
- **THEN** each step has the name that a phone in that language shows
