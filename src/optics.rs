//! The stages that spread light and chemistry across the frame, run as Core
//! ML networks so they can execute on the Neural Engine.
//!
//! The Neural Engine only runs neural-network layers in half precision, and
//! it has no random numbers, so it can't develop crystals. What it is very
//! good at is convolution, and two parts of the film process are exactly
//! that:
//!
//! - halation, where light reflected off the back of the film base
//!   re-exposes the emulsion in a wide glow, and
//! - inhibition, where developer exhaustion and DIR-coupler inhibitors
//!   diffuse sideways from dense areas and slow development nearby.
//!
//! Each becomes a small network of depthwise Gaussian convolutions and 1x1
//! channel mixes, written straight to the Core ML protobuf format (no
//! coremltools or Xcode needed), compiled once per image size and cached.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::mpsc;

use anyhow::{Context, Result, anyhow, bail};
use block2::RcBlock;
use objc2::AnyThread;
use objc2::Message as _;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_core_ml::{
    MLComputePlan, MLComputeUnits, MLDictionaryFeatureProvider, MLFeatureProvider, MLFeatureValue,
    MLGPUComputeDevice, MLModel, MLModelConfiguration, MLMultiArray, MLMultiArrayDataType,
    MLNeuralEngineComputeDevice,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};

use crate::protobuf::Message;

/// Largest Gaussian sigma, in pixels, in one convolution. Wider blurs run
/// as several passes, because the Neural Engine handles small kernels far
/// better than large ones.
const MAX_SIGMA_PER_PASS: f32 = 2.0;

/// Where the optics networks run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Target {
    /// The Neural Engine, falling back to the CPU for anything it can't run.
    NeuralEngine,
    /// The GPU, falling back to the CPU.
    Gpu,
    /// The CPU alone.
    Cpu,
}

impl Target {
    fn compute_units(self) -> MLComputeUnits {
        match self {
            Target::NeuralEngine => MLComputeUnits::CPUAndNeuralEngine,
            Target::Gpu => MLComputeUnits::CPUAndGPU,
            Target::Cpu => MLComputeUnits::CPUOnly,
        }
    }
}

/// A Core ML network that takes one `[channels, height, width]` array and
/// returns another of the same shape.
pub struct Network {
    name: &'static str,
    channels: usize,
    height: usize,
    width: usize,
    input: &'static str,
    output: &'static str,
    layers: Vec<Message>,
}

impl Network {
    pub fn new(
        name: &'static str,
        channels: usize,
        height: usize,
        width: usize,
        input: &'static str,
        output: &'static str,
    ) -> Network {
        Network {
            name,
            channels,
            height,
            width,
            input,
            output,
            layers: Vec::new(),
        }
    }

    /// Adds a Gaussian blur of every channel from `input` to `output`, as
    /// row and column passes.
    pub fn blur(&mut self, input: &str, output: &str, sigma: f32) {
        let passes = ((sigma / MAX_SIGMA_PER_PASS).powi(2)).ceil().max(1.0) as usize;
        let sigma_per_pass = sigma / (passes as f32).sqrt();
        let kernel = gaussian_kernel(sigma_per_pass);

        let mut current = input.to_owned();
        for pass in 0..passes {
            let row_output = format!("{output}_pass{pass}_rows");
            self.depthwise(&current, &row_output, &kernel, Direction::Rows);
            let column_output = if pass + 1 == passes {
                output.to_owned()
            } else {
                format!("{output}_pass{pass}_columns")
            };
            self.depthwise(&row_output, &column_output, &kernel, Direction::Columns);
            current = column_output;
        }
    }

    /// Adds a 1x1 convolution: output channel `row` is the sum of
    /// `matrix[row][column]` times input channel `column`.
    pub fn mix(&mut self, input: &str, output: &str, matrix: &[[f32; 3]; 3]) {
        let channels = self.channels;
        let mut weights = Vec::with_capacity(channels * channels);
        for row in &matrix[..channels] {
            weights.extend_from_slice(&row[..channels]);
        }
        let mut params = Message::new();
        params
            .varint(1, channels as u64) // outputChannels
            .varint(2, channels as u64) // kernelChannels
            .varint(10, 1) // nGroups
            .packed_varints(20, &[1, 1]) // kernelSize
            .packed_varints(30, &[1, 1]) // stride
            .packed_varints(40, &[1, 1]) // dilationFactor
            .message(51, &Message::new()) // same padding
            .bool(70, false) // hasBias
            .message(90, Message::new().packed_floats(1, &weights));
        self.push_layer(input, output, 100, &params);
    }

    /// Adds `a + b` into `output`.
    pub fn add(&mut self, a: &str, b: &str, output: &str) {
        let mut layer = Message::new();
        layer
            .string(1, output)
            .string(2, a)
            .string(2, b)
            .string(3, output);
        layer.message(230, &Message::new()); // add
        self.layers.push(layer);
    }

    fn depthwise(&mut self, input: &str, output: &str, kernel: &[f32], direction: Direction) {
        let channels = self.channels;
        let size = kernel.len() as u64;
        let kernel_size = match direction {
            Direction::Rows => [1, size],
            Direction::Columns => [size, 1],
        };
        let weights: Vec<f32> = (0..channels).flat_map(|_| kernel.iter().copied()).collect();
        let mut params = Message::new();
        params
            .varint(1, channels as u64) // outputChannels
            .varint(2, 1) // kernelChannels: one input channel per group
            .varint(10, channels as u64) // nGroups: one group per channel
            .packed_varints(20, &kernel_size)
            .packed_varints(30, &[1, 1])
            .packed_varints(40, &[1, 1])
            .message(51, &Message::new()) // same padding, zeros outside the frame
            .bool(70, false)
            .message(90, Message::new().packed_floats(1, &weights));
        self.push_layer(input, output, 100, &params);
    }

    fn push_layer(&mut self, input: &str, output: &str, kind_field: u32, params: &Message) {
        let mut layer = Message::new();
        layer.string(1, output).string(2, input).string(3, output);
        layer.message(kind_field, params);
        self.layers.push(layer);
    }

    /// Encodes the network as a Core ML `Model` message.
    fn to_model_bytes(&self) -> Vec<u8> {
        // ArrayFeatureType.ArrayDataType.FLOAT32
        const FLOAT32: u64 = 65568;
        let shape = [self.channels as u64, self.height as u64, self.width as u64];
        let feature = |name: &str| {
            let mut array = Message::new();
            array.packed_varints(1, &shape).varint(2, FLOAT32);
            let mut feature_type = Message::new();
            feature_type.message(5, &array); // multiArrayType
            let mut description = Message::new();
            description.string(1, name).message(3, &feature_type);
            description
        };

        let mut model_description = Message::new();
        model_description
            .message(1, &feature(self.input))
            .message(10, &feature(self.output));

        let mut network = Message::new();
        for layer in &self.layers {
            network.message(1, layer);
        }

        let mut model = Message::new();
        // Version 4 (iOS 13 / macOS 10.15) is the first to accept rank-3
        // multi-array inputs mapped as [C, H, W].
        model
            .varint(1, 4)
            .message(2, &model_description)
            .message(500, &network);
        model.into_bytes()
    }

    /// Compiles the network (or reuses a cached compile) and loads it for
    /// `target`.
    fn load(&self, bytes: &[u8], key: &str, target: Target) -> Result<Loaded> {
        let compiled = compiled_model(key, bytes)?;
        let url = file_url(&compiled);
        // SAFETY: plain Objective-C object creation and property setting.
        let configuration = unsafe { MLModelConfiguration::new() };
        unsafe { configuration.setComputeUnits(target.compute_units()) };
        // SAFETY: `url` points at a compiled model directory.
        let model = unsafe { MLModel::modelWithContentsOfURL_configuration_error(&url, &configuration) }
            .map_err(|error| anyhow!("Core ML could not load the {} network: {error}", self.name))?;
        let mut loaded = Loaded {
            name: self.name,
            model,
            shape: [self.channels, self.height, self.width],
            input: self.input,
            output: self.output,
            placement: None,
        };
        loaded.placement = plan_placement(self.name, &url, &configuration).ok();
        Ok(loaded)
    }
}

/// Loaded networks, kept so that a roll of frames pays for loading once per
/// image size instead of once per frame. Loading onto the Neural Engine
/// takes tens of milliseconds, several times longer than a run.
pub struct Models {
    target: Target,
    loaded: HashMap<String, Loaded>,
}

impl Models {
    pub fn new(target: Target) -> Models {
        Models {
            target,
            loaded: HashMap::new(),
        }
    }

    /// Returns the loaded copy of `network`, loading it the first time.
    pub fn load(&mut self, network: &Network) -> Result<&Loaded> {
        let bytes = network.to_model_bytes();
        let key = model_key(network.name, &bytes);
        if !self.loaded.contains_key(&key) {
            let loaded = network.load(&bytes, &key, self.target)?;
            self.loaded.insert(key.clone(), loaded);
        }
        Ok(&self.loaded[&key])
    }
}

/// Names a model by its contents, for the in-memory and on-disk caches.
fn model_key(name: &str, bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{name}-{:016x}", hasher.finish())
}

enum Direction {
    Rows,
    Columns,
}

/// A normalised Gaussian kernel reaching three sigma either side.
fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let sigma = sigma.max(0.3);
    let radius = (3.0 * sigma).ceil() as i32;
    let mut kernel: Vec<f32> = (-radius..=radius)
        .map(|offset| (-(offset * offset) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = kernel.iter().sum();
    for weight in &mut kernel {
        *weight /= total;
    }
    kernel
}

/// Writes the model to the cache and compiles it, unless a compile of the
/// same bytes is already there. Returns the `.mlmodelc` directory.
fn compiled_model(key: &str, bytes: &[u8]) -> Result<PathBuf> {
    let cache = cache_directory()?;
    let compiled = cache.join(format!("{key}.mlmodelc"));
    if compiled.is_dir() {
        return Ok(compiled);
    }

    let source = cache.join(format!("{key}.mlmodel"));
    std::fs::write(&source, bytes).with_context(|| format!("could not write {}", source.display()))?;
    // The synchronous compile is deprecated in favour of a callback, but it
    // does the same thing and we have nothing else to do meanwhile.
    #[allow(deprecated)]
    // SAFETY: `source` is a model file we just wrote.
    let temporary = unsafe { MLModel::compileModelAtURL_error(&file_url(&source)) }
        .map_err(|error| anyhow!("Core ML could not compile {}: {error}", source.display()))?;
    let temporary = temporary
        .path()
        .map(|path| PathBuf::from(path.to_string()))
        .context("Core ML returned a compiled model with no file path")?;

    // Core ML compiles into a temporary directory; another soup may have
    // finished the same model meanwhile, which is fine.
    if let Err(error) = std::fs::rename(&temporary, &compiled)
        && !compiled.is_dir()
    {
        return Err(error)
            .with_context(|| format!("could not move {} to {}", temporary.display(), compiled.display()));
    }
    let _ = std::fs::remove_file(&source);
    Ok(compiled)
}

fn cache_directory() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    let directory = Path::new(&home).join("Library/Caches/soup/models");
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("could not create {}", directory.display()))?;
    Ok(directory)
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

/// A compiled network, ready to run.
pub struct Loaded {
    name: &'static str,
    model: Retained<MLModel>,
    shape: [usize; 3],
    input: &'static str,
    output: &'static str,
    /// Where Core ML plans to run each layer, if it could tell us.
    pub placement: Option<Placement>,
}

/// Which processor Core ML plans to run each layer of a network on.
#[derive(Debug, Default, Clone, Copy)]
pub struct Placement {
    pub neural_engine: usize,
    pub gpu: usize,
    pub cpu: usize,
}

impl Loaded {
    /// Runs the network on `input` and writes its result to `output`. Both
    /// hold `channels * height * width` floats, channel by channel.
    pub fn run(&self, input: &mut [f32], output: &mut [f32]) -> Result<()> {
        let [channels, height, width] = self.shape;
        let count = channels * height * width;
        if input.len() < count || output.len() < count {
            bail!(
                "the {} network needs {count} floats but was given {} in and {} out",
                self.name,
                input.len(),
                output.len()
            );
        }

        let shape = numbers(&[channels, height, width]);
        let strides = numbers(&[height * width, width, 1]);
        // SAFETY: `input` outlives the prediction below, and Core ML only
        // reads it. No deallocator: we still own the memory.
        let array = unsafe {
            MLMultiArray::initWithDataPointer_shape_dataType_strides_deallocator_error(
                MLMultiArray::alloc(),
                NonNull::from(&mut input[0]).cast(),
                &shape,
                MLMultiArrayDataType::Float32,
                &strides,
                None,
            )
        }
        .map_err(|error| anyhow!("Core ML could not wrap the {} input: {error}", self.name))?;

        // SAFETY: plain Core ML object creation; the dictionary holds
        // MLFeatureValues as the initialiser requires.
        let result = unsafe {
            let value = MLFeatureValue::featureValueWithMultiArray(&array);
            let key = NSString::from_str(self.input);
            let dictionary: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_retained_objects(
                &[&*key],
                &[Retained::into_super(Retained::into_super(value))],
            );
            let provider = MLDictionaryFeatureProvider::initWithDictionary_error(
                MLDictionaryFeatureProvider::alloc(),
                &dictionary,
            )
            .map_err(|error| anyhow!("Core ML refused the {} input: {error}", self.name))?;
            self.model
                .predictionFromFeatures_error(ProtocolObject::from_ref(&*provider))
                .map_err(|error| anyhow!("Core ML could not run the {} network: {error}", self.name))?
        };

        // SAFETY: reading a feature the model declares.
        let result = unsafe { result.featureValueForName(&NSString::from_str(self.output)) }
            .and_then(|value| unsafe { value.multiArrayValue() })
            .with_context(|| format!("the {} network returned no {}", self.name, self.output))?;
        copy_out(&result, [channels, height, width], output)
            .with_context(|| format!("could not read the {} network's output", self.name))
    }
}

/// Asks Core ML where it would run each layer of a compiled network.
fn plan_placement(name: &str, url: &NSURL, configuration: &MLModelConfiguration) -> Result<Placement> {
    let (sender, receiver) = mpsc::channel();
    let handler = RcBlock::new(move |plan: *mut MLComputePlan, error: *mut NSError| {
        // SAFETY: Core ML passes either a plan or an error, each
        // retained for the duration of the call.
        let outcome = match unsafe { (plan.as_ref(), error.as_ref()) } {
            (Some(plan), _) => Ok(plan.retain()),
            (None, Some(error)) => Err(error.to_string()),
            (None, None) => Err("no plan and no error".to_owned()),
        };
        let _ = sender.send(outcome);
    });
    // SAFETY: the URL and configuration are the ones the model loaded
    // from; the block lives until Core ML has called it.
    unsafe { MLComputePlan::loadContentsOfURL_configuration_completionHandler(url, configuration, &handler) };
    let plan = receiver
        .recv()
        .context("Core ML dropped the compute plan request")?
        .map_err(|error| anyhow!("Core ML could not plan the {} network: {error}", name))?;

    let mut placement = Placement::default();
    // SAFETY: reading properties of a loaded plan.
    let layers = unsafe { plan.modelStructure().neuralNetwork() }
        .map(|network| unsafe { network.layers() })
        .context("the compute plan has no neural network")?;
    for layer in layers.iter() {
        let Some(usage) = (unsafe { plan.computeDeviceUsageForNeuralNetworkLayer(&layer) }) else {
            continue;
        };
        let device = unsafe { usage.preferredComputeDevice() };
        let device: &AnyObject = device.as_ref();
        if device.downcast_ref::<MLNeuralEngineComputeDevice>().is_some() {
            placement.neural_engine += 1;
        } else if device.downcast_ref::<MLGPUComputeDevice>().is_some() {
            placement.gpu += 1;
        } else {
            placement.cpu += 1;
        }
    }
    Ok(placement)
}

fn numbers(values: &[usize]) -> Retained<NSArray<NSNumber>> {
    let numbers: Vec<_> = values.iter().map(|&value| NSNumber::new_usize(value)).collect();
    NSArray::from_retained_slice(&numbers)
}

/// Copies a `[channels, height, width]` result, which Core ML may hand back
/// padded, in half precision, or with extra leading dimensions of size 1,
/// into a dense float slice.
fn copy_out(array: &MLMultiArray, shape: [usize; 3], output: &mut [f32]) -> Result<()> {
    // SAFETY: reading the array's metadata.
    let (dimensions, strides, data_type) = unsafe {
        let dimensions: Vec<usize> = array.shape().iter().map(|n| n.as_usize()).collect();
        let strides: Vec<usize> = array.strides().iter().map(|n| n.as_usize()).collect();
        (dimensions, strides, array.dataType())
    };
    let rank = dimensions.len();
    if rank < 3 || dimensions[rank - 3..] != shape || dimensions[..rank - 3].iter().any(|&d| d != 1) {
        bail!("expected shape {shape:?}, got {dimensions:?}");
    }
    let [channel_stride, row_stride, column_stride] =
        [strides[rank - 3], strides[rank - 2], strides[rank - 1]];
    let [channels, height, width] = shape;

    #[allow(deprecated)]
    // SAFETY: `dataPointer` stays valid while `array` is alive, and every
    // index below is within the shape and strides Core ML reported.
    let data = unsafe { array.dataPointer() };
    for channel in 0..channels {
        for row in 0..height {
            for column in 0..width {
                let source = channel * channel_stride + row * row_stride + column * column_stride;
                let value = match data_type {
                    MLMultiArrayDataType::Float32 => unsafe { *data.cast::<f32>().as_ptr().add(source) },
                    MLMultiArrayDataType::Float16 => {
                        half_to_f32(unsafe { *data.cast::<u16>().as_ptr().add(source) })
                    }
                    MLMultiArrayDataType::Double => unsafe {
                        *data.cast::<f64>().as_ptr().add(source) as f32
                    },
                    other => bail!("unexpected output data type {other:?}"),
                };
                output[(channel * height + row) * width + column] = value;
            }
        }
    }
    Ok(())
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = (bits >> 10) & 0x1F;
    let fraction = (bits & 0x3FF) as f32;
    match exponent {
        0 => sign * fraction * 2f32.powi(-24),
        0x1F if fraction == 0.0 => sign * f32::INFINITY,
        0x1F => f32::NAN,
        _ => sign * (1.0 + fraction / 1024.0) * 2f32.powi(exponent as i32 - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaussian_kernel_sums_to_one() {
        let kernel = gaussian_kernel(1.7);
        assert_eq!(kernel.len(), 2 * 6 + 1);
        assert!((kernel.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn half_to_f32_decodes_known_values() {
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0xC000), -2.0);
        assert_eq!(half_to_f32(0x7BFF), 65504.0);
    }

    /// Runs a blur network through Core ML and checks it spreads a point of
    /// light into a Gaussian that keeps its total. This needs Core ML, so it
    /// only runs on a Mac.
    #[test]
    fn blur_network_keeps_total_light() {
        let (channels, height, width) = (3, 32, 40);
        let mut network = Network::new("test-blur", channels, height, width, "light", "blurred");
        network.blur("light", "blurred", 3.0);
        let mut models = Models::new(Target::Cpu);
        let loaded = models.load(&network).expect("load");

        let mut input = vec![0.0; channels * height * width];
        input[16 * width + 20] = 1.0;
        let mut output = vec![0.0; input.len()];
        loaded.run(&mut input, &mut output).expect("run");

        let total: f32 = output[..height * width].iter().sum();
        assert!((total - 1.0).abs() < 1e-3, "total {total}");
        assert!(output[16 * width + 20] < 0.05, "peak {}", output[16 * width + 20]);
    }

    /// The Neural Engine computes in half precision; its halation result
    /// should still match the CPU's to within a fraction of a percent of
    /// the brightest value.
    #[test]
    fn neural_engine_matches_cpu() {
        let (channels, height, width) = (3, 48, 64);
        let mut network = Network::new("test-glow", channels, height, width, "light", "glow");
        network.blur("light", "near", 1.5);
        network.blur("near", "far", 4.0);
        let mix = [[0.05, 0.01, 0.0], [0.01, 0.005, 0.0], [0.0, 0.0, 0.0]];
        network.mix("near", "near_glow", &mix);
        network.mix("far", "far_glow", &mix);
        network.add("near_glow", "far_glow", "glow");

        let mut input: Vec<f32> = (0..channels * height * width)
            .map(|i| if i % 97 == 0 { 40.0 } else { 0.18 })
            .collect();
        let mut on_cpu = vec![0.0; input.len()];
        let mut on_neural_engine = vec![0.0; input.len()];
        let mut cpu = Models::new(Target::Cpu);
        let mut neural_engine = Models::new(Target::NeuralEngine);
        cpu.load(&network).unwrap().run(&mut input, &mut on_cpu).unwrap();
        neural_engine
            .load(&network)
            .unwrap()
            .run(&mut input, &mut on_neural_engine)
            .unwrap();

        let largest = on_cpu.iter().copied().fold(0.0f32, f32::max);
        let worst = on_cpu
            .iter()
            .zip(&on_neural_engine)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(largest > 0.0);
        assert!(
            worst < 0.005 * largest,
            "worst difference {worst} against largest {largest}"
        );
    }
}
