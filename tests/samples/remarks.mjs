// Sample messages that teach the helper what a correction sounds like. Meaning is compared, so other wordings and languages work too.
// All invented. One message per line.
const lines = (text) => text.trim().split("\n");
export const CORRECTIONS = lines(`
that's wrong
no, that's not what I asked for
you misunderstood me
I already told you not to do that
you made the same mistake again
you broke something that was working
stop doing that
that is not what I meant
you forgot what I said earlier
undo that, it was right before
why did you change that without asking
you ignored my instructions
this still doesn't work after your fix
you did the wrong thing
I said the other one, not this one
you deleted something I needed
you used the wrong one
you keep doing it the old way
it was fine before you touched it
you skipped part of what I asked
you overwrote my work
you said it was fixed but it is still broken
you made it worse
that is the wrong file
you mixed them up
I told you blue, not green
I wanted the long version
where did my introduction go
the sidebar has disappeared
why is everything in capitals now
it's still not saving
same error as before
that isn't the picture I sent you
we said Monday, not Tuesday
you left out the second half
read my message again please
that doesn't answer my question
I said no abbreviations
you changed the prices
I liked it better before
again with the exclamation marks
you put the date in twice
the name is spelled with a k, not a c
her name is Anna, not Anne
it should be 45, not 54
you're looking at the wrong year
I only wanted the first page changed
I didn't ask you to touch the header
you weren't supposed to publish it
who told you to remove that
hmm, that's not it
not quite, the arrow goes the other way
nope, try again
no, the one on the left
wrong folder
wrong language
I meant the garden, not the kitchen
I was talking about the second draft
this is far too formal, I asked for casual
too long, I said two sentences
I asked for a list and you wrote an essay
you gave me five, I need six
there are only three here and there should be four
half of it is missing
the last paragraph is gone
the button no longer does anything
now the menu is broken as well
your change made the page slower
the numbers don't add up, check them again
that total can't be right
you counted that one twice
you assumed I was in America, I'm not
that's not my address
this belongs to a different customer
you answered a question I didn't ask
I've told you three times now
how many times do I have to say it
as I said before, leave the footer alone
didn't we agree to keep the old logo
I thought I asked you to keep the comments
you promised to run the tests first
you didn't check whether it works
have you even opened the file
the file you mention doesn't exist
that function doesn't exist, you made it up
there is no such setting
that link goes nowhere
you quoted something I never wrote
those aren't my words
don't put words in my mouth
the picture is stretched now
the colours are the wrong way round
you turned it the wrong way
it's upside down
the columns are in the wrong order
the translation says the opposite
you translated the title, it should have stayed in English
that was meant to stay private
you sent it too early
why did you send that
please stop adding emojis
please don't do that again
put it back the way it was
bring back the old text
you removed the wrong line
you were meant to copy it, not move it
I asked you to move it, not copy it
that's last month's report
these figures are out of date
you're using the old password rules
this is the test version, I need the real one
still wrong
still too small
closer, but the title is still wrong
almost, but you forgot the commas
oh no, all my notes are gone
what happened to the table I had here
why is there a blank page at the end
why does it say Berlin when I live in Hamburg
that's not how you spell my name
actually it's the other way around
no, I said after lunch
not today, tomorrow
that's not true, the shop is closed on Mondays
you missed the point
you're not listening
this is not what we discussed
das stimmt nicht
nein, das andere
das habe ich nicht gesagt
non, ce n'est pas ça
tu as oublié la moitié
no, eso está mal
te dije que no lo cambiaras
non è quello che volevo
nee, dat klopt niet
não foi isso que eu pedi
`);
export const OTHERS = lines(`
fix the bug in the parser
please add a new page
thanks, that looks great
what does this do
write a story about someone who was wrong
continue with the next step
yes, go ahead
can you explain this
rename this function
make the button blue
there is an error in the log, please look
translate this sentence
delete the old files
run the tests
I like this version, keep it
search for a better option
the customer said their order was wrong, draft a reply
don't forget to save the file
start a new project
what changed in this version
find the mistakes in this text
tell me what you did
what is wrong with this sentence
write about a mistake in history
make it shorter
change the title
hello, can you help me
write me a short message
never mind, let's move on
I changed my mind, use the other one
I want a long version of this too
where is the introduction
add a sidebar
put everything in capitals
save it as a PDF
what does this error mean
here is the picture
schedule it for Monday
write the second half
read this message
I have a question
expand the abbreviations
update the prices
which one is better, the old or the new
remove the exclamation marks
add today's date at the top
how do you spell necessary
write a birthday card for Anna
change 54 to 45
compare this year with last year
only change the first page
leave the header as it is
publish it when you are ready
remove that line
yes, that's it
turn the arrow the other way
try again with a larger font
use the one on the left
make a new folder
which language is this written in
describe a garden in spring
look at the second draft
make it less formal
two sentences are enough
turn the list into an essay
give me five more
I need four of these
the rest is coming later, start with this part
add a last paragraph
what does this button do
the menu needs a new item
why is the page slow
add up these numbers
what is the total
count the words
I live in Canada, which plug do I need
my new address is below, update the form
this customer wants a refund, what are the rules
answer the question in the email
remind me three times before the deadline
how many times does the word appear
leave the footer alone for now
keep the old logo
keep the comments in
run the tests first, then commit
check whether it works
open the file
create the file if it doesn't exist
is there a setting for this
where does this link go
quote the first line of the poem
put this in your own words
stretch the picture to the full width
swap the colours
turn it by ninety degrees
sort the columns by name
what is the opposite of generous
keep the title in English
this is private, so don't include it in the report
send it tomorrow morning
use a few emojis
don't add any comments
put it at the top
restore the backup
remove the last line
copy it to the other folder
get last month's report
find newer figures
use the test version for now
the logo is too small, make it larger
perfect, now do the title
add commas to this list
summarise my notes
make a table from this
insert a blank page at the end
I'm moving from Hamburg to Berlin, what should I arrange
what does my name mean
how does it work the other way around
let's do it after lunch
I will do it tomorrow
is the shop open on Mondays
what is the main point
let's discuss the plan
my car won't start, what could it be
the server is down, find out why
a colleague made a mistake, how do I tell him kindly
my neighbour is too loud, write him a polite note
the app crashes when I open it
this test fails, take a look
the build is broken since the update of the library
I can't log in to my bank
I forgot my password for the printer
why do people lie
is this claim true or false
which of these answers is incorrect
write an error message for a missing file
what are common mistakes when learning to drive
stop the server
no thanks
no problem
no, that's all for today
not yet, I'll tell you when
sorry, one more thing
wait a moment
oh nice
wow, that was quick
good, that fixed it
it works now
übersetze das bitte
kannst du mir helfen
peux-tu m'expliquer ceci
añade una página más
grazie, va bene così
kun je dit korter maken
pode continuar
`);
