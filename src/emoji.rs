//! The emoji for messages and reactions: the ones used lately, all of them by kind, and a search.

use crate::bidi::Tip;
use crate::theme::{Pal, bold, font, icon, icon_font};
use egui::{Align, Align2, CornerRadius, Id, Margin, Sense, Ui, pos2, vec2};

const CELL: f32 = 36.0;
const ROW: usize = 9;

/// What's offered first as long as nothing else has been used.
const USUAL: [&str; 2 * ROW] = ["👍", "❤", "😂", "😮", "😢", "🙏", "🎉", "👏", "🔥", "😀", "😍", "🤔", "👀", "✅", "💯", "😊", "🙌", "😅"];

/// "Frequently used": the ones used last, and enough of the usual ones for two rows.
pub fn often(used: &[String]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for e in used.iter().map(|e| drawn(e)).chain(USUAL.map(String::from)) {
        if v.len() < 2 * ROW && !v.contains(&e) {
            v.push(e);
        }
    }
    v
}

/// An emoji as it's drawn here (the sign after some has no shape of its own).
pub fn drawn(e: &str) -> String {
    e.replace('\u{FE0F}', "")
}

/// An emoji as it's written in a mail: without a sign after them some are black and white
/// characters in other apps, like ❤ and ☺.
pub fn written(e: &str) -> String {
    use unicode_properties::{EmojiStatus, UnicodeEmoji};
    let mut c = e.chars();
    match (c.next(), c.next()) {
        (Some(c), None) if matches!(c.emoji_status(), EmojiStatus::EmojiOther | EmojiStatus::EmojiModifierBase | EmojiStatus::EmojiOtherAndEmojiComponent) => format!("{e}\u{FE0F}"),
        _ => e.to_string(),
    }
}

/// The words an emoji is found by.
fn name_of(e: &str) -> &'static str {
    EMOJI.iter().flat_map(|k| k.2).filter_map(|x| x.split_once(' ')).find(|x| x.0 == e).map_or("", |x| x.1)
}

/// What a search finds: the ones used most first, then those with just these words, then the ones
/// with words that begin like this.
fn search(find: &str, often: &[String]) -> Vec<&'static str> {
    let words: Vec<String> = find.to_lowercase().split_whitespace().map(drawn).collect();
    let mut v: Vec<((usize, bool), &'static str)> = vec![];
    for e in EMOJI.iter().flat_map(|k| k.2) {
        let (pic, name) = e.split_once(' ').unwrap_or((e, ""));
        if words.iter().all(|w| name.split(' ').any(|n| n.starts_with(w.as_str())) || pic == w) {
            let whole = words.iter().all(|w| name.split(' ').any(|n| n == w) || pic == w);
            v.push(((often.iter().position(|o| o == pic).unwrap_or(usize::MAX), !whole), *e));
        }
    }
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// The inside of the picker's popup. Returns the emoji that was picked. `first`: it just opened;
/// `often`: what comes before all the others.
pub fn picker(ui: &mut Ui, pal: &Pal, find: &mut String, first: bool, often: &[String]) -> Option<String> {
    let w = CELL * ROW as f32 + 12.0;
    ui.set_width(w);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let jump = Id::new("emoji_jump");
    // the kinds, by a picture each
    ui.horizontal(|ui| {
        let cw = w / (EMOJI.len() + 1) as f32;
        for (k, (name, pic)) in [("Frequently used", "🕒")].into_iter().chain(EMOJI.iter().map(|k| (k.0, k.1))).enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(cw, 34.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(6), pal.hover);
            }
            crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, pic, font(16.0), pal.text);
            if resp.tip(name).clicked() {
                find.clear();
                ui.data_mut(|d| d.insert_temp(jump, k));
            }
        }
    });
    ui.add_space(6.0);
    let r = crate::edit::text_edit(ui, find, font(14.0), false, "emoji_find", |t| t.desired_width(w - 16.0).hint_text("Search emojis").margin(Margin { left: 30, right: 8, top: 6, bottom: 6 }));
    crate::bidi::text(ui.painter(), pos2(r.rect.left() + 16.0, r.rect.center().y), Align2::CENTER_CENTER, icon::SEARCH, icon_font(13.0), pal.dim);
    if first {
        r.request_focus();
    }
    ui.add_space(6.0);
    let found = (!find.trim().is_empty()).then(|| search(find, often));
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("emoji_all").max_height(290.0).min_scrolled_height(290.0).auto_shrink([false, false]).show(ui, |ui| {
        let to: Option<usize> = ui.data_mut(|d| d.remove_temp(jump));
        let used: Vec<String> = often.iter().map(|e| format!("{e} {}", name_of(e))).collect();
        let kinds: Vec<(&str, Vec<&str>)> = match &found {
            Some(all) if all.is_empty() => vec![],
            Some(all) => vec![("Search results", all.clone())],
            None => [("Frequently used", used.iter().map(String::as_str).collect())].into_iter().chain(EMOJI.iter().map(|(name, _, all)| (*name, all.to_vec()))).collect(),
        };
        for (k, (name, all)) in kinds.into_iter().enumerate() {
            let (hr, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            crate::bidi::text(ui.painter(), hr.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, name, bold(12.0), pal.dim);
            if to == Some(k) {
                ui.scroll_to_rect(hr, Some(Align::TOP));
            }
            for row in all.chunks(ROW) {
                let (rr, _) = ui.allocate_exact_size(vec2(CELL * ROW as f32, CELL), Sense::hover());
                // (over a thousand: only those in view are drawn)
                if !ui.is_rect_visible(rr) {
                    continue;
                }
                for (i, e) in row.iter().enumerate() {
                    let (pic, name) = e.split_once(' ').unwrap_or((e, ""));
                    let r = egui::Rect::from_min_size(rr.min + vec2(i as f32 * CELL, 0.0), vec2(CELL, CELL));
                    let resp = ui.interact(r, Id::new(("emoji", k == 0, *e)), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(6), pal.hover);
                    }
                    crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, pic, font(22.0), pal.text);
                    if resp.tip(name).clicked() {
                        picked = Some(written(pic));
                    }
                }
            }
        }
        if found.as_ref().is_some_and(|f| f.is_empty()) {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(egui::RichText::new("No emoji found").color(pal.dim)));
        }
    });
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        picked = found.and_then(|f| f.first().and_then(|e| e.split_once(' '))).map(|e| written(e.0));
    }
    picked
}

/// Emoji by kind: the kind's name, the one it's shown by, and each with the words it's found by.
pub const EMOJI: [(&str, &str, &[&str]); 8] = [
    ("Smileys & emotion", "😀", &[
        "😀 grinning face happy smile", "😃 smiling open mouth happy smile", "😄 smiling open mouth and smiling eyes happy smile",
        "😁 grinning face smiling eyes grin happy", "😆 smiling open mouth and tightly-closed eyes", "😅 smiling open mouth and cold sweat phew",
        "🤣 rolling on the floor laughing lol laugh", "😂 face tears of joy lol laugh cry", "🙂 slightly smiling happy", "🙃 upside-down face",
        "😉 winking face wink", "😊 smiling eyes happy blush", "😇 smiling halo", "🥰 smiling eyes and three hearts love",
        "😍 smiling heart-shaped eyes love", "🤩 grinning face star eyes", "😘 face throwing a kiss love kiss", "😗 kissing face", "☺ white smiling",
        "😚 kissing face closed eyes", "😙 kissing face smiling eyes", "🥲 smiling tear", "😋 face savouring delicious food", "😛 face stuck-out tongue",
        "😜 face stuck-out tongue and winking eye", "🤪 grinning face one large and one small eye", "😝 face stuck-out tongue and tightly-closed eyes",
        "🤑 money-mouth face", "🤗 hugging face", "🤭 smiling eyes and hand covering mouth", "🤫 face finger covering closed lips",
        "🤔 thinking face hmm", "🤐 zipper-mouth face", "🤨 face one eyebrow raised", "😐 neutral face", "😑 expressionless face", "😶 face without mouth",
        "😏 smirking face", "😒 unamused face", "🙄 face rolling eyes", "😬 grimacing face", "🤥 lying face", "😌 relieved face", "😔 pensive face",
        "😪 sleepy face", "🤤 drooling face", "😴 sleeping face", "😷 face medical mask", "🤒 face thermometer", "🤕 face head-bandage", "🤢 nauseated face",
        "🤮 face open mouth vomiting", "🤧 sneezing face", "🥵 overheated face", "🥶 freezing face", "🥴 face uneven eyes and wavy mouth", "😵 dizzy face",
        "🤯 shocked face exploding head", "🤠 face cowboy hat", "🥳 face party horn and party hat", "🥸 disguised face", "😎 smiling sunglasses",
        "🤓 nerd face", "🧐 face monocle", "😕 confused face", "😟 worried face", "🙁 slightly frowning face", "☹ white frowning face",
        "😮 face open mouth", "😯 hushed face", "😲 astonished face", "😳 flushed face", "🥺 face pleading eyes", "😦 frowning face open mouth",
        "😧 anguished face", "😨 fearful face", "😰 face open mouth and cold sweat", "😥 disappointed but relieved face", "😢 crying face cry sad",
        "😭 loudly crying face cry sad", "😱 face screaming in fear", "😖 confounded face", "😣 persevering face", "😞 disappointed face",
        "😓 face cold sweat", "😩 weary face", "😫 tired face", "🥱 yawning face", "😤 face look of triumph", "😡 pouting face", "😠 angry face",
        "🤬 serious faces covering mouth", "😈 smiling horns", "👿 imp", "💀 skull", "☠ skull and crossbones", "💩 pile of poo", "🤡 clown face",
        "👹 japanese ogre", "👺 japanese goblin", "👻 ghost", "👽 extraterrestrial alien", "👾 alien monster", "🤖 robot face",
        "😺 smiling cat face open mouth", "😸 grinning cat face smiling eyes", "😹 cat face tears of joy", "😻 smiling cat face heart-shaped eyes",
        "😼 cat face wry smile", "😽 kissing cat face closed eyes", "🙀 weary cat face", "😿 crying cat face", "😾 pouting cat face",
        "🙈 see-no-evil monkey", "🙉 hear-no-evil monkey", "🙊 speak-no-evil monkey", "💋 kiss mark", "💌 love letter", "💘 heart arrow", "💝 heart ribbon",
        "💖 sparkling heart", "💗 growing heart", "💓 beating heart", "💞 revolving hearts", "💕 two hearts", "💟 heart decoration",
        "❣ heavy heart exclamation mark ornament", "💔 broken heart sad love", "❤ heavy black heart love red", "🧡 orange heart", "💛 yellow heart",
        "💚 green heart", "💙 blue heart", "💜 purple heart", "🤎 brown heart", "🖤 black heart", "🤍 white heart", "💯 hundred points hundred perfect",
        "💢 anger", "💥 collision", "💫 dizzy", "💦 splashing sweat", "💨 dash", "💣 bomb", "💬 speech balloon", "💭 thought balloon", "💤 sleeping",
    ]),
    ("People & body", "👋", &[
        "👋 waving hand", "🤚 raised back of hand", "🖐 raised hand fingers splayed", "✋ raised hand",
        "🖖 raised hand part between middle and ring fingers", "👌 ok hand ok perfect", "🤌 pinched fingers", "🤏 pinching hand", "✌ victory hand peace",
        "🤞 hand index and middle fingers crossed", "🤟 i love you hand", "🤘 sign of the horns", "🤙 call me hand",
        "👈 white left pointing backhand index", "👉 white right pointing backhand index", "👆 white up pointing backhand index",
        "🖕 reversed hand middle finger extended", "👇 white down pointing backhand index", "☝ white up pointing index", "👍 thumbs up like yes ok up",
        "👎 thumbs down dislike no down", "✊ raised fist", "👊 fisted hand", "🤛 left-facing fist", "🤜 right-facing fist",
        "👏 clapping hands bravo congratulations", "🙌 person raising both hands in celebration hooray", "👐 open hands", "🤲 palms up together",
        "🤝 handshake deal agree", "🙏 person folded hands thanks please pray high five", "✍ writing hand", "💅 nail polish", "🤳 selfie",
        "💪 flexed biceps strong", "🦾 mechanical arm", "🦵 leg", "🦶 foot", "👂 ear", "👃 nose", "🧠 brain", "🦷 tooth", "👀 eyes", "👁 eye", "👅 tongue",
        "👄 mouth", "👶 baby", "🧒 child", "👦 boy", "👧 girl", "🧑 adult", "👱 person blond hair", "👨 man", "🧔 bearded person", "👩 woman", "🧓 older adult",
        "👴 older man", "👵 older woman", "🙍 person frowning", "🙎 person pouting face", "🙅 face no good gesture", "🙆 face ok gesture",
        "💁 information desk person", "🙋 happy person raising one hand", "🧏 deaf person", "🙇 person bowing deeply", "🤦 face palm facepalm",
        "🤷 shrug shrug don't know", "👮 police officer", "🕵 sleuth or spy", "💂 guardsman", "👷 construction worker", "🤴 prince", "👸 princess",
        "👳 man turban", "🤵 man in tuxedo", "👰 bride veil", "🤰 pregnant woman", "🤱 breast-feeding", "👼 baby angel", "🎅 father christmas",
        "🤶 mother christmas", "🦸 superhero", "🦹 supervillain", "🧙 mage", "🧚 fairy", "🧛 vampire", "🧜 merperson", "🧝 elf", "🧟 zombie", "💆 face massage",
        "💇 haircut", "🚶 pedestrian", "🧍 standing person", "🧎 kneeling person", "🏃 runner", "💃 dancer", "🕺 man dancing", "👯 woman bunny ears",
        "🧖 person in steamy room", "🧗 person climbing", "🏇 horse racing", "⛷ skier", "🏂 snowboarder", "🏌 golfer", "🏄 surfer", "🚣 rowboat",
        "🏊 swimmer", "⛹ person ball", "🏋 weight lifter", "🚴 bicyclist", "🚵 mountain bicyclist", "🤸 person doing cartwheel", "🤼 wrestlers",
        "🤽 water polo", "🤾 handball", "🤹 juggling", "🧘 person in lotus position", "🛀 bath", "🛌 sleeping accommodation", "👭 two women holding hands",
        "👫 man and woman holding hands", "👬 two men holding hands", "💏 kiss", "💑 couple heart", "👪 family", "🗣 speaking head in silhouette",
        "👤 bust in silhouette", "👥 busts in silhouette", "👣 footprints",
    ]),
    ("Animals & nature", "🐻", &[
        "🐵 monkey face", "🐒 monkey", "🦍 gorilla", "🦧 orangutan", "🐶 dog face", "🐕 dog", "🦮 guide dog", "🐩 poodle", "🐺 wolf face", "🦊 fox face",
        "🦝 raccoon", "🐱 cat face", "🐈 cat", "🦁 lion face", "🐯 tiger face", "🐅 tiger", "🐆 leopard", "🐴 horse face", "🐎 horse", "🦄 unicorn face",
        "🦓 zebra face", "🦌 deer", "🐮 cow face", "🐂 ox", "🐃 water buffalo", "🐄 cow", "🐷 pig face", "🐖 pig", "🐗 boar", "🐽 pig nose", "🐏 ram", "🐑 sheep",
        "🐐 goat", "🐪 dromedary camel", "🐫 bactrian camel", "🦙 llama", "🦒 giraffe face", "🐘 elephant", "🦏 rhinoceros", "🦛 hippopotamus",
        "🐭 mouse face", "🐁 mouse", "🐀 rat", "🐹 hamster face", "🐰 rabbit face", "🐇 rabbit", "🐿 chipmunk", "🦔 hedgehog", "🦇 bat", "🐻 bear face",
        "🐨 koala", "🐼 panda face", "🦥 sloth", "🦦 otter", "🦨 skunk", "🦘 kangaroo", "🦡 badger", "🐾 paw prints", "🦃 turkey", "🐔 chicken", "🐓 rooster",
        "🐣 hatching chick", "🐤 baby chick", "🐥 front-facing baby chick", "🐦 bird", "🐧 penguin", "🕊 dove of peace", "🦅 eagle", "🦆 duck", "🦢 swan",
        "🦉 owl", "🦩 flamingo", "🦚 peacock", "🦜 parrot", "🐸 frog face", "🐊 crocodile", "🐢 turtle", "🦎 lizard", "🐍 snake", "🐲 dragon face", "🐉 dragon",
        "🦕 sauropod", "🦖 t-rex", "🐳 spouting whale", "🐋 whale", "🐬 dolphin", "🐟 fish", "🐠 tropical fish", "🐡 blowfish", "🦈 shark", "🐙 octopus",
        "🐚 spiral shell", "🐌 snail", "🦋 butterfly", "🐛 bug", "🐜 ant", "🐝 honeybee", "🐞 lady beetle", "🦗 cricket", "🕷 spider", "🕸 spider web",
        "🦂 scorpion", "🦟 mosquito", "🦠 microbe", "💐 bouquet", "🌸 cherry blossom", "💮 white flower", "🏵 rosette", "🌹 rose", "🥀 wilted flower",
        "🌺 hibiscus", "🌻 sunflower", "🌼 blossom", "🌷 tulip", "🌱 seedling", "🌲 evergreen tree", "🌳 deciduous tree", "🌴 palm tree", "🌵 cactus",
        "🌾 ear of rice", "🌿 herb", "☘ shamrock", "🍀 four leaf clover", "🍁 maple leaf", "🍂 fallen leaf", "🍃 leaf fluttering in wind",
    ]),
    ("Food & drink", "🍔", &[
        "🍇 grapes", "🍈 melon", "🍉 watermelon", "🍊 tangerine", "🍋 lemon", "🍌 banana", "🍍 pineapple", "🥭 mango", "🍎 red apple", "🍏 green apple",
        "🍐 pear", "🍑 peach", "🍒 cherries", "🍓 strawberry", "🥝 kiwifruit", "🍅 tomato", "🥥 coconut", "🥑 avocado", "🍆 aubergine", "🥔 potato", "🥕 carrot",
        "🌽 ear of maize", "🌶 hot pepper", "🥒 cucumber", "🥬 leafy green", "🥦 broccoli", "🧄 garlic", "🧅 onion", "🍄 mushroom", "🥜 peanuts", "🌰 chestnut",
        "🍞 bread", "🥐 croissant", "🥖 baguette bread", "🥨 pretzel", "🥯 bagel", "🥞 pancakes", "🧇 waffle", "🧀 cheese wedge", "🍖 meat on bone",
        "🍗 poultry leg", "🥩 cut of meat", "🥓 bacon", "🍔 hamburger", "🍟 french fries", "🍕 slice of pizza pizza", "🌭 hot dog", "🥪 sandwich", "🌮 taco",
        "🌯 burrito", "🥙 stuffed flatbread", "🧆 falafel", "🥚 egg", "🍳 cooking", "🥘 shallow pan of food", "🍲 pot of food", "🥣 bowl spoon",
        "🥗 green salad", "🍿 popcorn", "🧈 butter", "🧂 salt shaker", "🥫 canned food", "🍱 bento box", "🍘 rice cracker", "🍙 rice ball", "🍚 cooked rice",
        "🍛 curry and rice", "🍜 steaming bowl", "🍝 spaghetti", "🍠 roasted sweet potato", "🍢 oden", "🍣 sushi", "🍤 fried shrimp",
        "🍥 fish cake swirl design", "🥮 moon cake", "🍡 dango", "🥟 dumpling", "🥠 fortune cookie", "🥡 takeout box", "🦀 crab", "🦞 lobster", "🦐 shrimp",
        "🦑 squid", "🍦 soft ice cream", "🍧 shaved ice", "🍨 ice cream", "🍩 doughnut", "🍪 cookie", "🎂 birthday cake happy birthday", "🍰 shortcake",
        "🧁 cupcake", "🥧 pie", "🍫 chocolate bar", "🍬 candy", "🍭 lollipop", "🍮 custard", "🍯 honey pot", "🍼 baby bottle", "🥛 glass of milk",
        "☕ hot beverage coffee", "🍵 teacup without handle", "🍶 sake bottle and cup", "🍾 bottle popping cork", "🍷 wine glass", "🍸 cocktail glass",
        "🍹 tropical drink", "🍺 beer mug drink", "🍻 clinking beer mugs", "🥂 clinking glasses", "🥃 tumbler glass", "🥤 cup straw", "🧃 beverage box",
        "🧉 mate drink", "🧊 ice cube", "🥢 chopsticks", "🍽 fork and knife plate", "🍴 fork and knife", "🥄 spoon", "🔪 hocho",
    ]),
    ("Travel & places", "🚗", &[
        "🌍 earth globe europe-africa", "🌎 earth globe americas", "🌏 earth globe asia-australia", "🌐 globe meridians", "🗺 world map", "🧭 compass",
        "🏔 snow capped mountain", "⛰ mountain", "🌋 volcano", "🗻 mount fuji", "🏕 camping", "🏖 beach umbrella", "🏜 desert", "🏝 desert island",
        "🏞 national park", "🏟 stadium", "🏛 classical building", "🏗 building construction", "🧱 brick", "🏘 house buildings",
        "🏚 derelict house building", "🏠 house building", "🏡 house garden", "🏢 office building", "🏣 japanese post office", "🏤 european post office",
        "🏥 hospital", "🏦 bank", "🏨 hotel", "🏩 love hotel", "🏪 convenience store", "🏫 school", "🏬 department store", "🏭 factory", "🏯 japanese castle",
        "🏰 european castle", "💒 wedding", "🗼 tokyo tower", "🗽 statue of liberty", "⛪ church", "🕌 mosque", "🛕 hindu temple", "🕍 synagogue",
        "⛩ shinto shrine", "🕋 kaaba", "⛲ fountain", "⛺ tent", "🌁 foggy", "🌃 night stars", "🏙 cityscape", "🌄 sunrise over mountains", "🌅 sunrise",
        "🌆 cityscape at dusk", "🌇 sunset over buildings", "🌉 bridge at night", "♨ hot springs", "🎠 carousel horse", "🎡 ferris wheel",
        "🎢 roller coaster", "💈 barber pole", "🎪 circus tent", "🚂 steam locomotive", "🚃 railway car", "🚄 high-speed train",
        "🚅 high-speed train bullet nose", "🚆 train", "🚇 metro", "🚈 light rail", "🚉 station", "🚊 tram", "🚝 monorail", "🚞 mountain railway",
        "🚋 tram car", "🚌 bus", "🚍 oncoming bus", "🚎 trolleybus", "🚐 minibus", "🚑 ambulance", "🚒 fire engine", "🚓 police car", "🚔 oncoming police car",
        "🚕 taxi", "🚖 oncoming taxi", "🚗 automobile", "🚘 oncoming automobile", "🚙 recreational vehicle", "🚚 delivery truck", "🚛 articulated lorry",
        "🚜 tractor", "🏎 racing car", "🏍 racing motorcycle", "🛵 motor scooter", "🛺 auto rickshaw", "🚲 bicycle", "🛴 scooter", "🛹 skateboard",
        "🚏 bus stop", "🛣 motorway", "🛤 railway track", "⛽ fuel pump", "🚨 police cars revolving light", "🚥 horizontal traffic light",
        "🚦 vertical traffic light", "🛑 octagonal", "🚧 construction", "⚓ anchor", "⛵ sailboat", "🛶 canoe", "🚤 speedboat", "🛳 passenger ship",
        "⛴ ferry", "🛥 motor boat", "🚢 ship", "✈ airplane", "🛩 small airplane", "🛫 airplane departure", "🛬 airplane arriving", "🪂 parachute", "💺 seat",
        "🚁 helicopter", "🚟 suspension railway", "🚠 mountain cableway", "🚡 aerial tramway", "🛰 satellite", "🚀 rocket launch ship", "🛸 flying saucer",
        "🛎 bellhop bell", "🧳 luggage", "⌛ hourglass", "⏳ hourglass flowing sand", "⌚ watch", "⏰ alarm clock", "⏱ stopwatch", "⏲ timer clock",
        "🕰 mantelpiece clock", "🌑 new moon", "🌒 waxing crescent moon", "🌓 first quarter moon", "🌔 waxing gibbous moon", "🌕 full moon",
        "🌖 waning gibbous moon", "🌗 last quarter moon", "🌘 waning crescent moon", "🌙 crescent moon", "🌚 new moon face", "🌛 first quarter moon face",
        "🌜 last quarter moon face", "🌡 thermometer", "☀ black sun rays", "🌝 full moon face", "🌞 sun face", "🪐 ringed planet",
        "⭐ white medium star star favorite", "🌟 glowing star", "🌠 shooting star", "🌌 milky way", "☁ cloud", "⛅ sun behind cloud",
        "⛈ thunder cloud and rain", "🌤 white sun small cloud", "🌥 white sun behind cloud", "🌦 white sun behind cloud rain", "🌧 cloud rain",
        "🌨 cloud snow", "🌩 cloud lightning", "🌪 cloud tornado", "🌫 fog", "🌬 wind blowing face", "🌀 cyclone", "🌈 rainbow", "🌂 closed umbrella",
        "☂ umbrella", "☔ umbrella rain drops", "⚡ high voltage", "❄ snowflake", "☃ snowman", "⛄ snowman without snow", "☄ comet", "🔥 fire hot lit",
        "💧 droplet", "🌊 water wave",
    ]),
    ("Activities & events", "⚽", &[
        "🎃 jack-o-lantern", "🎄 christmas tree", "🎆 fireworks", "🎇 firework sparkler", "🧨 firecracker", "✨ sparkles shine new", "🎈 balloon",
        "🎉 party popper congratulations celebrate party", "🎊 confetti ball", "🎋 tanabata tree", "🎍 pine decoration", "🎎 japanese dolls",
        "🎏 carp streamer", "🎐 wind chime", "🎑 moon viewing ceremony", "🧧 red gift envelope", "🎀 ribbon", "🎁 wrapped present gift birthday",
        "🎗 reminder ribbon", "🎟 admission tickets", "🎫 ticket", "🎖 military medal", "🏆 trophy", "🏅 sports medal", "🥇 first place medal",
        "🥈 second place medal", "🥉 third place medal", "⚽ soccer ball", "⚾ baseball", "🥎 softball", "🏀 basketball and hoop", "🏐 volleyball",
        "🏈 american football", "🏉 rugby football", "🎾 tennis racquet and ball", "🥏 flying disc", "🎳 bowling", "🏏 cricket bat and ball",
        "🏑 field hockey stick and ball", "🏒 ice hockey stick and puck", "🥍 lacrosse stick and ball", "🏓 table tennis paddle and ball",
        "🏸 badminton racquet and shuttlecock", "🥊 boxing glove", "🥋 martial arts uniform", "🥅 goal net", "⛳ flag in hole", "⛸ ice skate",
        "🎣 fishing pole and fish", "🤿 diving mask", "🎽 running shirt sash", "🎿 ski and ski boot", "🛷 sled", "🥌 curling stone", "🎯 direct hit",
        "🪀 yo-yo", "🪁 kite", "🎱 billiards", "🔮 crystal ball", "🧿 nazar amulet", "🎮 video game", "🕹 joystick", "🎰 slot machine", "🎲 game die",
        "🧩 jigsaw puzzle piece", "🧸 teddy bear", "♠ black spade suit", "♥ black heart suit", "♦ black diamond suit", "♣ black club suit",
        "♟ black chess pawn", "🃏 playing card black joker", "🀄 mahjong tile red dragon", "🎴 flower playing cards", "🎭 performing arts",
        "🖼 frame picture", "🎨 artist palette", "🧵 spool of thread", "🧶 ball of yarn",
    ]),
    ("Objects", "💡", &[
        "👓 eyeglasses", "🕶 dark sunglasses", "🥽 goggles", "🥼 lab coat", "🦺 safety vest", "👔 necktie", "👕 t-shirt", "👖 jeans", "🧣 scarf", "🧤 gloves",
        "🧥 coat", "🧦 socks", "👗 dress", "👘 kimono", "🥻 sari", "🩱 one-piece swimsuit", "🩲 briefs", "🩳 shorts", "👙 bikini", "👚 womans clothes",
        "👛 purse", "👜 handbag", "👝 pouch", "🛍 shopping bags", "🎒 school satchel", "👞 mans shoe", "👟 athletic shoe", "🥾 hiking boot", "🥿 flat shoe",
        "👠 high-heeled shoe", "👡 womans sandal", "🩰 ballet shoes", "👢 womans boots", "👑 crown", "👒 womans hat", "🎩 top hat", "🎓 graduation cap",
        "🧢 billed cap", "⛑ helmet white cross", "📿 prayer beads", "💄 lipstick", "💍 ring", "💎 gem stone", "🔇 speaker cancellation stroke", "🔈 speaker",
        "🔉 speaker one sound wave", "🔊 speaker three sound waves", "📢 public address loudspeaker", "📣 cheering megaphone", "📯 postal horn", "🔔 bell",
        "🔕 bell cancellation stroke", "🎼 musical score", "🎵 musical note", "🎶 multiple musical notes", "🎙 studio microphone", "🎚 level slider",
        "🎛 control knobs", "🎤 microphone", "🎧 headphone", "📻 radio", "🎷 saxophone", "🎸 guitar", "🎹 musical keyboard", "🎺 trumpet", "🎻 violin",
        "🪕 banjo", "🥁 drum drumsticks", "📱 mobile phone", "📲 mobile phone rightwards arrow at left", "☎ black telephone", "📞 telephone receiver",
        "📟 pager", "📠 fax machine", "🔋 battery", "🔌 electric plug", "💻 personal computer", "🖥 desktop computer", "🖨 printer", "⌨ keyboard",
        "🖱 three button mouse", "🖲 trackball", "💽 minidisc", "💾 floppy disk", "💿 optical disc", "📀 dvd", "🧮 abacus", "🎥 movie camera",
        "🎞 film frames", "📽 film projector", "🎬 clapper board", "📺 television", "📷 camera", "📸 camera flash", "📹 video camera", "📼 videocassette",
        "🔍 left-pointing magnifying glass", "🔎 right-pointing magnifying glass", "🕯 candle", "💡 electric light bulb", "🔦 electric torch",
        "🏮 izakaya lantern", "🪔 diya lamp", "📔 notebook decorative cover", "📕 closed book", "📖 open book", "📗 green book", "📘 blue book",
        "📙 orange book", "📚 books", "📓 notebook", "📒 ledger", "📃 page curl", "📜 scroll", "📄 page facing up", "📰 newspaper", "🗞 rolled-up newspaper",
        "📑 bookmark tabs", "🔖 bookmark", "🏷 label", "💰 money bag", "💴 banknote yen", "💵 banknote dollar", "💶 banknote euro", "💷 banknote pound",
        "💸 money wings", "💳 credit card", "🧾 receipt", "✉ envelope", "📧 e-mail", "📨 incoming envelope", "📩 envelope downwards arrow above",
        "📤 outbox tray", "📥 inbox tray", "📦 package", "📫 closed mailbox raised flag", "📪 closed mailbox lowered flag", "📬 open mailbox raised flag",
        "📭 open mailbox lowered flag", "📮 postbox", "🗳 ballot box ballot", "✏ pencil", "✒ black nib", "🖋 lower left fountain pen",
        "🖊 lower left ballpoint pen", "🖌 lower left paintbrush", "🖍 lower left crayon", "📝 memo", "💼 briefcase", "📁 file folder",
        "📂 open file folder", "🗂 card index dividers", "📅 calendar", "📆 tear-off calendar", "🗒 spiral note pad", "🗓 spiral calendar pad",
        "📇 card index", "📈 chart upwards trend", "📉 chart downwards trend", "📊 bar chart", "📋 clipboard", "📌 pushpin", "📍 round pushpin",
        "📎 paperclip", "🖇 linked paperclips", "📏 straight ruler", "📐 triangular ruler", "✂ black scissors", "🗃 card file box", "🗄 file cabinet",
        "🗑 wastebasket", "🔒 lock", "🔓 open lock", "🔏 lock ink pen", "🔐 closed lock key", "🔑 key", "🗝 old key", "🔨 hammer", "🪓 axe", "⛏ pick",
        "⚒ hammer and pick", "🛠 hammer and wrench", "🗡 dagger knife", "⚔ crossed swords", "🔫 pistol", "🏹 bow and arrow", "🛡 shield", "🔧 wrench",
        "🔩 nut and bolt", "⚙ gear", "🗜 compression", "⚖ scales", "🦯 probing cane", "🔗 link", "⛓ chains", "🧰 toolbox", "🧲 magnet", "⚗ alembic",
        "🧪 test tube", "🧫 petri dish", "🧬 dna double helix", "🔬 microscope", "🔭 telescope", "📡 satellite antenna", "💉 syringe", "🩸 drop of blood",
        "💊 pill", "🩹 adhesive bandage", "🩺 stethoscope", "🚪 door", "🛏 bed", "🛋 couch and lamp", "🪑 chair", "🚽 toilet", "🚿 shower", "🛁 bathtub",
        "🪒 razor", "🧴 lotion bottle", "🧷 safety pin", "🧹 broom", "🧺 basket", "🧻 roll of paper", "🧼 bar of soap", "🧽 sponge", "🧯 fire extinguisher",
        "🛒 shopping trolley", "🚬 smoking",
    ]),
    ("Symbols", "✅", &[
        "✅ white heavy check mark done yes ok", "❎ negative squared cross mark", "✔ heavy check mark", "✖ heavy multiplication x",
        "❌ cross mark no wrong", "➕ heavy plus", "➖ heavy minus", "➗ heavy division", "➰ curly loop", "➿ double curly loop",
        "❓ black question mark ornament", "❔ white question mark ornament", "❕ white exclamation mark ornament", "❗ heavy exclamation mark",
        "‼ double exclamation mark", "⁉ exclamation question mark", "〰 wavy dash", "💲 heavy dollar", "⚕ staff of aesculapius",
        "♻ black universal recycling", "⚜ fleur-de-lis", "🔱 trident emblem", "📛 name badge", "🔰 japanese for beginner", "⭕ heavy large circle",
        "☑ ballot box check", "🔘 radio button", "🔴 large red circle", "🟠 large orange circle", "🟡 large yellow circle", "🟢 large green circle",
        "🔵 large blue circle", "🟣 large purple circle", "🟤 large brown circle", "⚫ medium black circle", "⚪ medium white circle",
        "🟥 large red square", "🟧 large orange square", "🟨 large yellow square", "🟩 large green square", "🟦 large blue square",
        "🟪 large purple square", "🟫 large brown square", "⬛ black large square", "⬜ white large square", "◼ black medium square",
        "◻ white medium square", "◾ black medium small square", "◽ white medium small square", "▪ black small square", "▫ white small square",
        "🔶 large orange diamond", "🔷 large blue diamond", "🔸 small orange diamond", "🔹 small blue diamond", "🔺 up-pointing red triangle",
        "🔻 down-pointing red triangle", "💠 diamond shape a dot inside", "🔲 black square button", "🔳 white square button", "🏁 chequered flag",
        "🚩 triangular flag on post", "🎌 crossed flags", "🏴 waving black flag", "🏳 waving white flag", "⬆ upwards black arrow", "↗ north east arrow",
        "➡ black rightwards arrow", "↘ south east arrow", "⬇ downwards black arrow", "↙ south west arrow", "⬅ leftwards black arrow",
        "↖ north west arrow", "↕ up down arrow", "↔ left right arrow", "↩ leftwards arrow hook", "↪ rightwards arrow hook",
        "⤴ arrow pointing rightwards then curving upwards", "⤵ arrow pointing rightwards then curving downwards",
        "🔃 clockwise downwards and upwards open circle arrows", "🔄 anticlockwise downwards and upwards open circle arrows",
        "🔙 back leftwards arrow above", "🔚 end leftwards arrow above", "🔛 on exclamation mark left right arrow above",
        "🔜 soon rightwards arrow above", "🔝 top upwards arrow above", "🛐 place of worship", "⚛ atom", "🕉 om", "✡ star of david", "☸ wheel of dharma",
        "☯ yin yang", "✝ latin cross", "☦ orthodox cross", "☪ star and crescent", "☮ peace", "🕎 menorah nine branches",
        "🔯 six pointed star middle dot", "♈ aries", "♉ taurus", "♊ gemini", "♋ cancer", "♌ leo", "♍ virgo", "♎ libra", "♏ scorpius", "♐ sagittarius",
        "♑ capricorn", "♒ aquarius", "♓ pisces", "⛎ ophiuchus", "🔀 twisted rightwards arrows",
        "🔁 clockwise rightwards and leftwards open circle arrows", "🔂 clockwise rightwards and leftwards open circle arrows circled one overlay",
        "▶ black right-pointing triangle", "⏩ black right-pointing double triangle", "⏭ black right-pointing double triangle vertical bar",
        "⏯ black right-pointing triangle double vertical bar", "◀ black left-pointing triangle", "⏪ black left-pointing double triangle",
        "⏮ black left-pointing double triangle vertical bar", "🔼 up-pointing small red triangle", "⏫ black up-pointing double triangle",
        "🔽 down-pointing small red triangle", "⏬ black down-pointing double triangle", "⏸ double vertical bar", "⏹ black square for stop",
        "⏺ black circle for record", "⏏ eject", "🎦 cinema", "🔅 low brightness", "🔆 high brightness", "📶 antenna bars", "📳 vibration mode",
        "📴 mobile phone off", "♀ female", "♂ male", "⚧ male stroke and male and female", "✳ eight spoked asterisk", "✴ eight pointed black star",
        "❇ sparkle", "© copyright", "® registered", "™ trade mark", "ℹ information source", "Ⓜ circled latin capital letter m",
        "🅰 negative squared latin capital letter a", "🅱 negative squared latin capital letter b", "🆎 negative squared ab",
        "🅾 negative squared latin capital letter o", "🆑 squared cl", "🆒 squared cool", "🆓 squared free", "🆔 squared id", "🆕 squared new",
        "🆖 squared ng", "🆗 squared ok", "🆘 squared sos", "🆙 squared up exclamation mark", "🆚 squared vs", "🚫 no entry", "⛔ no entry",
        "📵 no mobile phones", "🔞 no one under eighteen", "☢ radioactive", "☣ biohazard", "⚠ warning careful", "🚸 children crossing",
        "🏧 automated teller machine", "🚮 put litter in its place", "🚰 potable water", "♿ wheelchair", "🚹 mens", "🚺 womens", "🚻 restroom", "🚼 baby",
        "🚾 water closet", "🛂 passport control", "🛃 customs", "🛄 baggage claim", "🛅 left luggage",
    ]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_there_once_and_has_a_name() {
        let mut seen = std::collections::HashSet::new();
        for (_, pic, all) in EMOJI {
            assert!(all.iter().any(|e| e.starts_with(pic)), "{pic}");
            for e in all {
                let (pic, name) = e.split_once(' ').unwrap();
                assert!(seen.insert(pic) && !name.is_empty(), "{e}");
                assert_eq!(pic.chars().count(), 1);
            }
        }
    }

    #[test]
    fn in_color_everywhere() {
        assert_eq!(["❤", "☺", "✌", "☀", "🖐"].map(written), ["❤\u{FE0F}", "☺\u{FE0F}", "✌\u{FE0F}", "☀\u{FE0F}", "🖐\u{FE0F}"]);
        assert_eq!(["👍", "😀", "✅", "🎉", "🕒", "❤\u{FE0F}", "👨‍👩‍👧"].map(written), ["👍", "😀", "✅", "🎉", "🕒", "❤\u{FE0F}", "👨‍👩‍👧"]);
        assert_eq!(drawn("❤\u{FE0F}"), "❤");
        assert!(USUAL.iter().all(|e| !name_of(e).is_empty()));
    }

    #[test]
    fn found_by_a_word() {
        let first = |find: &str, often: &[String]| search(find, often).first().map_or("", |e| e.split_once(' ').unwrap().0);
        let usual = often(&[]);
        assert_eq!(["fire", "heart", "thumbs", "party", "laugh", "Hot Dog", "❤\u{FE0F}", "zzz"].map(|f| first(f, &usual)), ["🔥", "❤", "👍", "🎉", "😂", "🌭", "❤", ""]);
        // (what one uses oneself comes before that)
        assert_eq!(first("fire", &often(&["🚒".into()])), "🚒");
        // whole words before beginnings
        let cats = search("cat", &usual);
        assert!(cats.len() > 5 && cats[0].contains("cat"), "{cats:?}");
    }

    #[test]
    fn the_last_ones_come_first() {
        assert_eq!(often(&[]), USUAL);
        let v = often(&["🦊".into(), "❤\u{FE0F}".into()]);
        assert_eq!((v.len(), &v[..4]), (USUAL.len(), &["🦊", "❤", "👍", "😂"].map(String::from)[..]));
    }
}
