## ADDED Requirements

### Requirement: See the photo or the video
The window SHALL show what a photo or a video of the camera roll looks like, so that it is known before deciding to
delete it. It uses the still picture that the iPhone keeps of each one, so nothing else has to be installed. Videos are
not played.

#### Scenario: Point at it
- **WHEN** the pointer is on a photo or a video, in the grid or in the list of the biggest files
- **THEN** its picture is in the note beside the pointer

#### Scenario: Choose it
- **WHEN** a photo or a video is chosen
- **THEN** its picture is in the card, and a click on it shows it bigger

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
