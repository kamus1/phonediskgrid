## ADDED Requirements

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
