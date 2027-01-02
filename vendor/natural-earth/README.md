# Map outlines

`atlas.bin` holds the outlines TagCraft draws a Word map chart with when the file has none: the
countries of the world, their states, provinces and regions, the continents, and the counties of the
United States, with their names in about twenty-five languages. `craft-docx`'s
`src/read/chart/world.rs` reads it.

It is made from three files of Natural Earth (public domain, https://www.naturalearthdata.com), taken
on 2027-01-02 from the `geojson` folder of https://github.com/nvkelso/natural-earth-vector:
`ne_50m_admin_0_countries`, `ne_10m_admin_1_states_provinces` and `ne_10m_admin_2_counties`.
`make.py` makes it, and says at its head how; it needs only Python.
