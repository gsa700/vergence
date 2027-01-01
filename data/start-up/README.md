# The start-up screen

What is shown while a computer with an encrypted disk starts: Void's logo and
Vergence's, the question for the disk's password, and then that it goes on.
[Plymouth](https://www.freedesktop.org/wiki/Software/Plymouth/) shows it, from
the start-up image; `plymouth/` is its theme. Where Plymouth cannot run, dracut
asks in plain text, as it did before.

Every word is a picture, so that the start-up image needs no fonts. They are
made from the two logos and from the texts in the tool:

    cargo run -p vergence-install --example start_up_pictures

`void.svg` is Void Linux's own logo, from its void-artwork package (public
domain). `vergence.svg` is this project's.
