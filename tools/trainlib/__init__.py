"""Shared training library for tools/setup.py, tools/train.py and tools/labels.py.

One mechanism per job, driven by the model files in defs/models/: a new model is a new file there,
not new code. Modules:
  defs     loading defs/models/*.toml and the place and site lists
  dump     running `mapmaker dump` and reading what it wrote
  draw     geometry onto the training grid
  claims   matching claims against a model file's rules
  inputs   a model's input channels from a dump
  targets  per-pixel labels (allowed-class bitmasks, marks, lot partitions)
  guard    the holdout guard and the site split
  unet     the small U-Net every image model uses
  augment  dihedral, photometric and modality-dropout augmentation
  seg      training and evaluating image models
  tiles    tiled inference with sine-weighted blending and flip averaging
  metrics  per-class and per-object scores (never a composite)
  export   ONNX export, the model index and the hard error when a model is missing
  features per-object feature rows for tabular models
  gbdt     tabular models (gradient-boosted trees) and their JSON export
  chips    per-building image chips and the attribute classifier
  plans    floor-plan corpora, the template library and the interior priors
  reference  the old models' input layouts, for comparing a retrain against them
"""
