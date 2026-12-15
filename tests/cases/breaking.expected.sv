module breaking;
  assign shift_sbmode = (RV32B != RV32BNone)
      ? (operator_i == ALU_BSET) | (operator_i == ALU_BCLR)
      : 1'b0;
  assign long_or      = alpha_signal_one | beta_signal_two
      | gamma_signal_three | delta_signal_four;
  initial begin
    $display(
      "wrong: %0d + %0d + %0d gave %0d",
      a_value,
      b_value,
      carry_in,
      result
    );
    $display(
      "FAIL: adder8, %0d wrong addition(s) out of %0d",
      errors,
      checked,
      extra_argument_xx,
      another
    );
    if (alpha_signal_one && beta_signal_two
        && gamma_signal_three) out_signal <= 1;
  end
  assign idx = data[WIDTH-1:0] + mem[i+1];
endmodule
