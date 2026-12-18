module width_40 (
  input  logic       clk,
  input  logic [7:0] data_in,
  output logic [7:0] data_out
);
  assign data_out =
      (data_in & mask_value)
          | (other_value ^ third_value)
          | fourth;
  assign sel      = enable_signal
      ? first_alternative_value
      : second_alternative_value;
  assign cat      = {
    upper_half_of_word,
    lower_half_of_word,
    parity_bit,
    valid_bit
  };
  always_ff @(posedge clk) begin
    if (request_valid && grant_ready
        && !fifo_full_flag) begin
      result_register <=
          compute_function(
            argument_one,
            argument_two,
            argument_three
          );
    end
  end
  assign very_long_identifier_that_cannot_fit_anywhere_at_all =
      x;
  initial
    $display(
      "a string literal that is longer than forty columns by itself"
    );
endmodule
