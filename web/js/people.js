// Made-up people: faces of nobody real, and whole families to go with them.
import { prepare } from './facemaker.js';

export const LOOKS = [['south-asian', 'South Asian'], ['east-asian', 'East Asian'], ['southeast-asian', 'Southeast Asian'], ['middle-eastern', 'Middle Eastern'], ['african', 'African'], ['european', 'European'], ['latin', 'Latin American'], ['mixed', 'Mixed']];
export const HAIR = [['', 'Any'], ['short', 'Short'], ['long', 'Long'], ['curly', 'Curly'], ['tied', 'Tied back'], ['grey', 'Grey'], ['bald', 'Bald'], ['headscarf', 'Headscarf']];
export const EXTRAS = [['glasses', 'Glasses'], ['beard', 'Beard'], ['moustache', 'Moustache'], ['earrings', 'Earrings']];
/** relationship: [woman, typical age] */
export const ROLES = {
  Mother: [true, 52], Father: [false, 56], Sister: [true, 26], Brother: [false, 29], Grandmother: [true, 74], Grandfather: [false, 77],
  Wife: [true, 33], Husband: [false, 35], Daughter: [true, 20], Son: [false, 21], Aunt: [true, 47], Uncle: [false, 50], Cousin: [true, 24], Friend: [false, 28],
};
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
