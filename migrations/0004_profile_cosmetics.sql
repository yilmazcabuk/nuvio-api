ALTER TABLE profiles ADD COLUMN profile_background_id text, ADD COLUMN profile_background_url text;

INSERT INTO avatar_catalog (id, display_name, storage_path, category, sort_order, bg_color) VALUES
    ('sky-ember', 'Ember', 'sky/ember.png', 'Sky', 0, '#FF875F'),
    ('sky-lagoon', 'Lagoon', 'sky/lagoon.png', 'Sky', 1, '#41DFC1'),
    ('sky-orchid', 'Orchid', 'sky/orchid.png', 'Sky', 2, '#D782FF'),
    ('sky-glacier', 'Glacier', 'sky/glacier.png', 'Sky', 3, '#67BDFF'),
    ('sky-eclipse', 'Eclipse', 'sky/eclipse.png', 'Sky', 4, '#FFCD68')
ON CONFLICT (id) DO NOTHING;
