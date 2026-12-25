"""Makes assets/icons.ttf and src/icons.rs: the icons Gmail uses, taken from Google's Material
Symbols (Apache License 2.0, see LICENSE-icons.txt).

    python assets/icons.py "MaterialSymbolsOutlined[FILL,GRAD,opsz,wght].ttf"

(from https://github.com/google/material-design-icons, folder variablefont, with the .codepoints
file next to it; needs fontTools)
"""
import os
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

# our name, Google's name (with a + for the filled one, a ~ for its mirror image)
ICONS = """
MENU menu
SEARCH search
TUNE tune
SETTINGS settings
HELP help
MAIL mail
ALL_MAIL stacked_email
INBOX inbox
STAR star
STAR_FILL star+
CLOCK schedule
SEND send
DRAFT draft
DELETE delete
SPAM report
LABEL label
LABEL_FILL label+
IMPORTANT label_important
IMPORTANT_FILL label_important+
ARCHIVE archive
READ drafts
UNREAD mark_email_unread
REFRESH refresh
MORE more_horiz
MORE_V more_vert
LEFT chevron_left
RIGHT chevron_right
DOWN keyboard_arrow_down
UP keyboard_arrow_up
DROP arrow_drop_down
BACK arrow_back
REPLY reply
REPLY_ALL reply_all
FORWARD reply~
ATTACH attach_file
ATTACHED attachment
PEOPLE group
PERSON person
ADD_PERSON person_add
SIGN_OUT logout
DOWNLOAD download
OPEN open_in_new
CLOSE close
MINIMIZE minimize
EXPAND open_in_full
SHRINK close_fullscreen
BELL notifications
MUTE notifications_off
INFO info
CHAT forum
TAG sell
CHECK check
BOX check_box_outline_blank
BOX_CHECKED check_box+
BOX_PARTIAL indeterminate_check_box+
PENCIL edit
PRINT print
UNDO undo
REDO redo
FOLDER folder
MOVE drive_file_move
FILTER filter_list
BLOCK block
LINK link
SCHEDULE schedule_send
CODE code
PICTURE image
SPLIT vertical_split
DENSITY density_medium
KEYBOARD keyboard
ADD add
SWITCH swap_horiz
PLAY play_arrow
COPY content_copy
SMILE mood
UNFOLD_ALL unfold_more
FOLD_ALL unfold_less
FILE draft+
OUTBOX outbox
BOLD format_bold
ITALIC format_italic
UNDERLINE format_underlined
STRIKE strikethrough_s
TEXT_COLOR format_color_text
TEXT_SIZE format_size
FORMAT text_format
ALIGN_LEFT format_align_left
ALIGN_CENTER format_align_center
ALIGN_RIGHT format_align_right
NUMBERS format_list_numbered
BULLETS format_list_bulleted
OUTDENT format_indent_decrease
INDENT format_indent_increase
QUOTE format_quote
UNFORMAT format_clear
LTR format_textdirection_l_to_r
RTL format_textdirection_r_to_l
SIGN ink_pen
OFFLINE cloud_off
EVENT event
PLACE location_on
DIRECTIONS directions
DELETE_FOREVER delete_forever
RESTORE restore_from_trash
TO_INBOX move_to_inbox
ZOOM_IN zoom_in
ZOOM_OUT zoom_out
PALETTE palette
WARNING warning
ERROR error
SNIPPET text_snippet
WORDS short_text
BAG shopping_bag
SPELL spellcheck
HISTORY history
VIDEO videocam
FORWARD_FILE forward_to_inbox
WEB open_in_browser
EYE visibility
LOCK lock+
LOCK_OPEN no_encryption+
FILE_PDF picture_as_pdf+
FILE_TEXT description+
FILE_TABLE table+
FILE_SLIDES slideshow+
FILE_ZIP folder_zip+
FILE_PICTURE image+
FILE_SOUND audio_file+
FILE_VIDEO movie+
DRAG drag_indicator
CANCEL_SEND cancel_schedule_send
INBOX_FILL inbox+
ALL_MAIL_FILL stacked_email+
CLOCK_FILL schedule+
SEND_FILL send+
SCHEDULE_FILL schedule_send+
DRAFT_FILL draft+
DELETE_FILL delete+
SPAM_FILL report+
PEOPLE_FILL group+
INFO_FILL info+
CHAT_FILL forum+
TAG_FILL sell+
"""

# 960 units are the icon's box: at font size 15 it's 20 pixels, Gmail's size. It hangs a little
# under the line, so that an icon in a text is level with the letters.
EM, BOTTOM = 720, -192
FIRST = 0xF0001

here = os.path.dirname(os.path.abspath(__file__))


def instance(path, fill):
    return instantiateVariableFont(TTFont(path), {"FILL": fill, "GRAD": 0, "opsz": 20, "wght": 400})


def main():
    fonts = [instance(sys.argv[1], 0), instance(sys.argv[1], 1)]
    codes = dict(line.split() for line in open(sys.argv[1].removesuffix(".ttf") + ".codepoints"))
    glyphs, widths, cmap, consts, seen = {}, {}, {}, [], {}
    pen = TTGlyphPen(None)
    pen.moveTo((60, 0)), pen.lineTo((60, 700)), pen.lineTo((400, 700)), pen.lineTo((400, 0)), pen.closePath()
    glyphs[".notdef"], widths[".notdef"] = pen.glyph(), 460
    for line in ICONS.split("\n"):
        if not line.strip():
            continue
        name, google = line.split()
        if google not in seen:
            font = fonts[google.endswith("+")]
            shape = font.getGlyphSet()[font.getBestCmap()[int(codes[google.rstrip("+~")], 16)]]
            pen = TTGlyphPen(None)
            shape.draw(TransformPen(pen, (-1, 0, 0, 1, shape.width, BOTTOM) if "~" in google else (1, 0, 0, 1, 0, BOTTOM)))
            key = google.replace("+", ".fill").replace("~", ".mirror")
            glyphs[key], widths[key] = pen.glyph(), shape.width
            seen[google] = FIRST + len(seen)
            cmap[seen[google]] = key
        consts.append(f'pub const {name}: &str = "\\u{{{seen[google]:X}}}";')
    fb = FontBuilder(EM, isTTF=True)
    fb.setupGlyphOrder(list(glyphs))
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({k: (w, fb.font["glyf"][k].xMin if fb.font["glyf"][k].numberOfContours else 0) for k, w in widths.items()})
    fb.setupHorizontalHeader(ascent=960 + BOTTOM, descent=BOTTOM)
    fb.setupOS2(sTypoAscender=960 + BOTTOM, sTypoDescender=BOTTOM, sTypoLineGap=0, usWinAscent=960 + BOTTOM, usWinDescent=-BOTTOM)
    fb.setupNameTable({"familyName": "gmail-rs icons", "styleName": "Regular", "copyright": "Material Symbols, Copyright Google LLC, Apache License 2.0. A subset, made by assets/icons.py."})
    fb.setupPost(keepGlyphNames=False)
    fb.save(os.path.join(here, "icons.ttf"))
    with open(os.path.join(here, "..", "src", "icons.rs"), "w", encoding="utf-8", newline="\n") as f:
        f.write("//! Google's Material Symbols that Gmail uses, in assets/icons.ttf. Made by assets/icons.py.\n#![allow(dead_code)]\n\n")
        f.write("\n".join(consts) + "\n")
    print(len(seen), "icons,", os.path.getsize(os.path.join(here, "icons.ttf")), "bytes")


main()
