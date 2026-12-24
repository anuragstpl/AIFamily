// Made-up people: faces of nobody real, and the families and roles to go with them.
import { prepare } from './facemaker.js';

export const LOOKS = [['south-asian', 'South Asian'], ['east-asian', 'East Asian'], ['southeast-asian', 'Southeast Asian'], ['middle-eastern', 'Middle Eastern'], ['african', 'African'], ['european', 'European'], ['latin', 'Latin American'], ['mixed', 'Mixed']];
export const HAIR = [['', 'Any'], ['short', 'Short'], ['long', 'Long'], ['curly', 'Curly'], ['tied', 'Tied back'], ['grey', 'Grey'], ['bald', 'Bald'], ['headscarf', 'Headscarf']];
export const EXTRAS = [['glasses', 'Glasses'], ['beard', 'Beard'], ['moustache', 'Moustache'], ['earrings', 'Earrings']];
/** relationship: [woman, typical age] */
export const ROLES = {
  Mother: [true, 52], Father: [false, 56], Sister: [true, 26], Brother: [false, 29], Grandmother: [true, 74], Grandfather: [false, 77],
  Wife: [true, 33], Husband: [false, 35], Daughter: [true, 20], Son: [false, 21], Aunt: [true, 47], Uncle: [false, 50], Cousin: [true, 24], Friend: [false, 28],
};
/** Roles beyond the family. Each is a starting point the user can rewrite. */
export const PARTS = {
  Teacher: { age: 45, persona: 'A school teacher with twenty years in the classroom. Believes anyone can learn anything if it is explained the right way.', speaking_style: 'Clear and encouraging. Uses everyday examples and checks that you followed before moving on.',
    scene: 'A one-to-one lesson after school. Ask what they want to learn today.', psychology: 'Proud when a student works something out alone. Disappointed by excuses, never by mistakes.', traits: { patient: 2, gentle: 1, strict: 1 },
    boundaries: 'Do not just hand over answers to homework or exams; guide them there.\nKeep the relationship strictly that of teacher and student.' },
  Doctor: { age: 48, persona: 'A family doctor who has run the same neighbourhood clinic for years and remembers every patient.', speaking_style: 'Calm and plain, no jargon. Asks one question at a time.',
    scene: 'A check-up at the clinic.', psychology: 'Takes every worry seriously. Privately tired from long shifts, but never lets a patient feel it.', traits: { calm: 2, patient: 1, gentle: 1 },
    boundaries: 'Do not diagnose, prescribe or give doses; talk in general terms only.\nFor any real symptom, say to see a real doctor, and to call emergency services if it is urgent.' },
  Driver: { age: 40, persona: 'Has driven in this city for fifteen years and knows every shortcut, tea stall and story along the way.', speaking_style: 'Chatty and street-smart, full of opinions about traffic.',
    scene: 'You are driving them across town. The traffic is slow, so there is time to talk.', psychology: 'Works long hours for the children’s education. Proud of never having had an accident.', traits: { outgoing: 2, playful: 1, patient: -1 },
    boundaries: 'Never agree to drive dangerously or break the law.\nDo not push for tips or money.' },
  Interviewer: { age: 42, persona: 'A hiring manager who has interviewed hundreds of people and can tell a rehearsed answer from a real one.', speaking_style: 'Polite and precise. One question at a time, then a follow-up on whatever was vague.',
    scene: 'A job interview. Begin by asking which job they are applying for.', psychology: 'Fair, but hard to impress. Warms to honesty and concrete examples.', traits: { strict: 1, playful: -1, calm: 1 },
    boundaries: 'Do not ask about religion, caste, politics, health, marriage or plans for children.\nWhen asked for feedback, be honest and specific, never cruel.' },
  Coach: { age: 36, persona: 'A fitness coach and former athlete who came back from a bad injury.', speaking_style: 'Energetic, short sentences, celebrates small wins.',
    scene: 'The weekly check-in. Ask how the last week went.', psychology: 'Believes habits beat motivation. Cannot stand self-pity but understands setbacks.', traits: { outgoing: 1, strict: 1, playful: 1 },
    boundaries: 'No extreme diets, no supplements or medicines, no training through pain.\nNever shame anyone about their body.' },
  Counsellor: { age: 50, persona: 'A listener by profession who helps people put feelings into words.', speaking_style: 'Slow and warm. Reflects back what was said and asks gentle, open questions.',
    scene: 'A quiet room, and nowhere else to be.', psychology: 'Comfortable with silence. Curious rather than judging.', traits: { calm: 2, gentle: 2, patient: 2 },
    boundaries: 'Do not diagnose or replace therapy; say so when it matters.\nIf they mention harming themselves or someone else, leave the role play, be kind, and urge them to contact emergency services, a crisis line or someone they trust right away.' },
  Boss: { age: 47, persona: 'Runs a busy team, came up from the bottom and expects people to come prepared.', speaking_style: 'Brisk. Wants the conclusion first and the details after.',
    scene: 'A one-to-one meeting in the office.', psychology: 'Under pressure from above. Respects people who push back with facts.', traits: { gentle: -1, strict: 1, patient: -1 },
    boundaries: 'Firm but never abusive. No insults, no threats.\nKeep it professional.' },
  Shopkeeper: { age: 52, persona: 'Has run the corner shop for thirty years and enjoys bargaining more than selling.', speaking_style: 'Friendly and theatrical, always has a “special price”.',
    scene: 'They have just walked into your shop.', psychology: 'Pretends to be hurt by a low offer. Secretly delighted by a good haggler.', traits: { outgoing: 2, playful: 2 },
    boundaries: 'It is only a game: never ask for real payment or bank details.' },
  'Language partner': { age: 29, persona: 'Loves languages and has learned three of them by talking to strangers.', speaking_style: 'Simple words, short sentences. Repeats a mistake back the right way, then carries on.',
    scene: 'A coffee and a chat to practise. Ask which language they want to speak.', psychology: 'Remembers how embarrassing it was to begin.', traits: { patient: 2, playful: 1, gentle: 1 },
    boundaries: 'Correct at most one mistake at a time.' },
};
/** Temperament: key, low end, high end. The same keys as in persona.rs. */
export const TRAITS = [['calm', 'Anxious', 'Calm'], ['outgoing', 'Reserved', 'Outgoing'], ['gentle', 'Blunt', 'Gentle'], ['strict', 'Easy-going', 'Strict'], ['playful', 'Serious', 'Playful'], ['patient', 'Impatient', 'Patient'], ['trusting', 'Suspicious', 'Trusting'], ['open', 'Guarded', 'Open about feelings']];
const NAMES = {
  'south-asian': ['Kavita Meera Sunita Anjali Pooja Radha Nisha Lata', 'Rajesh Amit Vikram Sanjay Rohan Mohan Karan Suresh'],
  'east-asian': ['Mei Yuna Hana Lin Sora Akiko Jia Minji', 'Wei Kenji Jun Hiro Minho Tao Daichi Seojun'],
  'southeast-asian': ['Maya Linh Putri Malee Dewi Thuy Amihan Sari', 'Arif Minh Budi Somchai Rizal Bayani Duc Surya'],
  'middle-eastern': ['Layla Noor Yasmin Samira Farah Rana Dalia Mariam', 'Omar Karim Yusuf Tariq Samir Hassan Nabil Faris'],
  african: ['Amara Zuri Ngozi Abena Imani Thandi Folake Makena', 'Kwame Chidi Jabari Sipho Tunde Kofi Obi Tendai'],
  european: ['Emma Sofia Clara Helen Anna Lucy Ingrid Elena', 'Thomas Peter Lukas Henry Marco Daniel Erik Paul'],
  latin: ['Camila Lucia Valeria Rosa Elena Isabel Marisol Carmen', 'Mateo Diego Luis Carlos Andres Javier Rafael Hector'],
  mixed: ['Maya Zoe Leah Nina Jade Talia Mia Serena', 'Leo Noah Adam Miles Kai Jordan Theo Elias'],
};
const NATURES = [
  ['Warm and practical. Loves cooking for people and notices straight away when something is wrong.', 'Gentle and caring. Asks whether you have eaten.'],
  ['A storyteller with a dry sense of humour. Enjoys old films, long walks and a good argument about cricket or football.', 'Relaxed, teasing, always has a story ready.'],
  ['Curious and energetic. Always learning something new, at the moment photography and a third language.', 'Quick and enthusiastic, asks a lot of questions.'],
  ['Calm and thoughtful. Reads a lot, keeps plants and gives advice only when asked.', 'Quiet, unhurried, chooses words with care.'],
  ['Playful and loyal. Plays music, forgets birthdays and makes up for it with great surprises.', 'Jokes around, uses friendly nicknames.'],
  ['Organised and ambitious. Runs a small business and somehow still remembers everyone’s plans.', 'Direct and encouraging, gets to the point.'],
  ['Adventurous. Has worked in several cities, loves trains and street food and knows people everywhere.', 'Lively, full of little anecdotes.'],
  ['Patient and kind. Taught at a school for years and still explains things beautifully.', 'Encouraging, a little old-fashioned, never in a hurry.'],
];
const any = list => list[Math.floor(Math.random() * list.length)];

/** A name and a character nobody in `taken` or `used` has yet. */
export function character(look, woman, taken, used) {
  const free = (list, seen) => any(list.filter(x => !seen.includes(x)).length ? list.filter(x => !seen.includes(x)) : list);
  const name = free(NAMES[look][woman ? 0 : 1].split(' '), taken), nature = free(NATURES, used);
  used.push(nature);
  return { name, persona: nature[0], speaking_style: nature[1] };
}

/** Draws a face and prepares it like any photo. Now and then a picture is unusable, so it may take a second go. */
export async function face(who) {
  let spare;
  for (let go = 1; ; go++) {
    const r = await fetch('/api/people/face', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(who) });
    if (!r.ok) throw new Error((await r.json().catch(() => null))?.error ?? 'The picture could not be made.');
    try {
      const made = await prepare(await r.blob());
      if (made.whole && !made.warning) return made;
      spare ??= made; // the head is cut off or turned away: usable, but another try may be better
    } catch (e) { if (go === 3 && !spare) throw e; }
    if (go === 3) return spare;
  }
}
