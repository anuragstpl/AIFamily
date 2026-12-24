# AI Family

A Windows desktop app where your family, and anyone else you like to talk to, live as talking 3D characters: a mother, a teacher, a doctor, a driver. Call someone by name and they answer; others who are listening may join in.

[![Sunita answers while the others turn to listen](docs/demo.gif)](docs/demo.mp4)

**[Watch the 90-second demo with sound](docs/demo.mp4)**. Everyone in the pictures and the video is made up by the app; none of them exist. In the video the replies come from Claude and the voices from Speechify.

- **3D heads from one photo**, made on an ordinary processor, no graphics card needed. They blink, look at whoever is talking and move their lips to the sound.
- **Real conversations:** say a name and that person answers. A sister who overhears can join in.
- **Any role:** nine ready-made ones (teacher, doctor, driver, interviewer, coach, counsellor, boss, shopkeeper, language partner) or your own. Give each a persona, a situation, a psychology and boundaries they keep to. Groups on Home decide who is in the room.
- **Your choice of AI:** Ollama on your own computer, any OpenAI-compatible service or Claude, with a different one for each person if you like.
- **Listens on your computer** and tells apart the languages you speak. Hindi uses AI4Bharat's IndicConformer: on 30 FLEURS test recordings it got 8% of the words wrong (Whisper small: 63% on ten of them, where IndicConformer had 7%). Whisper does the rest.
- **Voices:** built in, from Speechify, or copied from a short recording with that person's permission.
- **Memory:** they learn from your conversations and from documents, chats and links you add. Remove one memory, one person's or everyone's.
- **No photos?** Make up people who do not exist, a whole family at once if you like.

| | |
| --- | --- |
| ![Conversation](docs/conversation.png) | ![Making up a family](docs/make-up-a-family.png) |
| ![Voice and AI settings for one person](docs/voice-and-ai.png) | ![What a person remembers](docs/memory.png) |

## Run

You need Windows 10 or 11, [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

1. Build the file that moves the 3D heads. It derives from FLAME, whose licence does not allow it to be shared here; [`tools/make_rig.py`](tools/make_rig.py) explains the download and makes it with one command. Without it the app runs, but photos do not turn into 3D heads.
2. Build and start the app:

```
cargo build --release
target\release\aifamily.exe
```

The executable is self-contained. Data lives in `%LOCALAPPDATA%\AIFamily\data`.

1. **AI models**: add Ollama (free, local, from ollama.com, then `ollama pull llama3.2`), an OpenAI-compatible service or Claude, and choose a default model.
2. **Settings**: enter your name, tick the languages you speak, then download Whisper, Hindi listening (197 MB, if you speak it) and the natural voices once. What others *reply in* is a separate choice.
   - **Faster voices:** paste a [Speechify](https://platform.speechify.ai) API key in *Settings*. The free plan includes 333,000 characters a month with Simba 3.5, the model that speaks Hindi. If the service fails, the voices on this computer take over. *Voices* in Settings, or *Voice service* in a person's *Voice and AI* tab, chooses between Speechify and this computer.
3. **Avatars**: download the 3D builder once (2.4 GB). Every photo then becomes a realistic 3D head in a few minutes, in the background.
4. **Home**: add people, give them a photo, a story and, if you like, their own model and voice.
   - **No family photos?** *Make up people* (Home or Avatars) creates people who do not exist, each with a face, name, character and voice. *New avatar* can make up a single face. One download of 2.1 GB; adults only.
   - **Their real voice:** in a person's *Voice and AI* tab, record them or choose a recording (10 to 20 seconds of clear speech). One download of 380 MB. Works in the languages the natural voices speak. Only copy a voice with that person's permission.
5. Tap the microphone (or press Space) and say "Priya, how was your day?"

## How it works

| Part | Where |
| --- | --- |
| Who answers, who joins in, cleaning replies | `src/director.rs` |
| Recognising names, including Hindi script and Whisper's spellings | `src/names.rs` |
| A turn, interruption, learning memories | `src/chat.rs` |
| Persona documents, retrieval, prompts | `src/persona.rs` |
| Ollama / OpenAI-compatible / Claude streaming | `src/llm.rs` |
| Local whisper.cpp install and process | `src/whisper.rs` |
| Listening to Hindi (IndicConformer through sherpa-onnx) | `src/hindi.rs` |
| Finding and cutting out the face in a photo | `web/js/facemaker.js` |
| Photo to 3D head: LAM's network in plain Rust, on the processor | `src/sculpt.rs` |
| The background queue that makes heads | `src/heads.rs` |
| Drawing and animating heads | `web/js/splat.js`, `web/js/avatar.js` |
| Natural voices (Supertonic 3 through sherpa-onnx) | `src/speech.rs` |
| Online voices (Speechify) | `src/speechify.rs` |
| Copied voices: natural voices re-voiced by Chatterbox Turbo's sound stage | `src/clone.rs` |
| Made-up faces: SD-Turbo through stable-diffusion.cpp | `src/people.rs`, `web/js/people.js` |
| Microphone, speech output and reading lip shapes from sound | `web/js/voice.js` |

A copied voice is stored as a small voice print; the recording itself is not kept. Photos, voice prints, memories and documents stay on this computer. When someone uses a cloud model, their persona, relevant memories and the conversation are sent to that service. With Speechify connected, the words they speak are sent there. Speech recognition always runs on this computer and picks between the languages ticked under *You speak*. API keys are kept in Windows Credential Manager. *Clear all memory* in a person's *Memory* tab (or *Everyone’s memory* in Settings, for everyone) makes them forget everything they learned and heard; the visible conversation, their files and everyone else's memory stay.

## Develop

`cargo test` runs the unit tests and whole conversations against a scripted model. In debug builds `web/` is read from disk, so reload to see changes. `--serve` runs without a window, `--port=N` changes the port and `AIFAMILY_DATA` the data folder.

`cargo test --release same_as_the_original -- --ignored` compares the Rust network with the original PyTorch code; see the comment on that test for the files it needs.

`AIFAMILY_VOICES=<data>/voices AIFAMILY_SAMPLE=<24 kHz mono 16-bit WAV> cargo test --release real_voices -- --ignored --nocapture` copies a voice and writes the results beside the sample.

## Licences

The avatar network is [LAM](https://github.com/aigc3d/LAM) (SIGGRAPH 2025). Its repository licenses the weights **CC BY-NC 4.0: non-commercial use only**. `web/heads/rig.bin`, which you build yourself, is derived from the FLAME head model (Max Planck Institute): non-commercial, and not to be redistributed. Check both before sharing or selling anything built with them. The natural voices are Supertonic 3 (OpenRAIL). Voice copying uses [Chatterbox Turbo](https://huggingface.co/ResembleAI/chatterbox-turbo-ONNX) (MIT). Made-up faces use SD-Turbo under Stability AI's own licence, which restricts commercial use, with [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) and TAESD (both MIT).

Bundled libraries: three.js (MIT), MediaPipe Tasks Vision and its face and selfie models (Apache 2.0), Bricolage Grotesque (OFL).
