## ADDED Requirements

### Requirement: Menu of each thing
A click with the right button on anything, in the grid, in the lists or in its card, SHALL choose it and open a menu
with what can be done with it.

#### Scenario: Options
- **WHEN** the menu is open
- **THEN** it offers to open the folder, to copy the path and to see it in the other view, only when each one makes sense,
  and to delete, in red and with the icon of a bin

#### Scenario: It cannot be deleted from here
- **WHEN** it is something that this program cannot delete, like a folder or a part of iOS
- **THEN** the option to delete is grey and says why, and the card says how to do it on the iPhone if there is a way

### Requirement: Delete an app
The program SHALL delete an app from the iPhone, with all its data, with the service that iOS has for it.

#### Scenario: Confirm
- **WHEN** the option to delete is chosen
- **THEN** a question says which app it is, how much it takes, and that its data is lost and cannot be recovered, and
  nothing is deleted until the red button is clicked; Esc, Enter and a click outside do not delete

#### Scenario: Deleted
- **WHEN** the iPhone does not have the app any more
- **THEN** it disappears from the window, which stays in the same place, and after a scan over the cable the iPhone is
  scanned again for the new sizes

#### Scenario: Not deleted
- **WHEN** the iPhone still has the app after asking for it
- **THEN** the window says that it was not deleted and why, and shows the same as before

#### Scenario: Another iPhone
- **WHEN** the iPhone that is plugged in is not the one that was read, or the report came from a file
- **THEN** no app can be deleted

#### Scenario: Apps of iOS
- **WHEN** the app came with iOS, or two apps have the same name
- **THEN** it cannot be deleted from the program

### Requirement: Delete a photo or a video
The program SHALL delete a photo or a video by asking the iPhone for it in its camera mode, which leaves the Photos app in
order, and never by deleting its file. On Linux and on Windows; not on Mac for now.

#### Scenario: Confirm
- **WHEN** the option to delete is chosen
- **THEN** the question shows its picture, its name and its size, and says that it is deleted at once and cannot be
  recovered, with the same care as with an app

#### Scenario: The right one
- **WHEN** the camera mode does not have exactly one of the same kind, with the same name or exact size, and taken at the
  same moment, or the file is not the one that was read
- **THEN** nothing is deleted, and the window says why

#### Scenario: The right iPhone
- **WHEN** what answers in the camera mode does not say that it is the iPhone that was read
- **THEN** nothing is deleted, and the window says that it is not plugged in

#### Scenario: Deleted
- **WHEN** the file is not on the iPhone any more
- **THEN** it disappears from the window, without another scan; a Live Photo goes away with the part that moves

#### Scenario: The part that moves
- **WHEN** it is the part of a Live Photo that moves
- **THEN** it cannot be deleted alone, and the menu says that it goes away with the photo

### Requirement: Same place with new data
The window SHALL stay in the same folder, with the same folders open, when the same iPhone is scanned again.

#### Scenario: The folder is not there any more
- **WHEN** the folder that was open does not exist in the new data
- **THEN** the window shows the closest one around it that does
